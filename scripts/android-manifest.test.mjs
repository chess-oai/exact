// The Android manifest fragment's allow-list (LLP 1133.030 D9): what a package may add, and each refusal by name.
import { test, expect } from 'bun:test';
import assert from 'node:assert/strict';
import { existsSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fragmentPermissions, manifestFragment } from './android-manifest.mjs';
import { androidImplementations, appleImplementations, webImplementations } from '../js/bake/src/typescript.mjs';
import { composedModule } from '../host/apple/compose.mjs';
import { packageConfig } from '../js/bake/src/package-config.mjs';
import { need } from './coverage.mjs';
import { EXE } from './paths.mjs';

const built = (...tools) => {
  const debug = resolve(import.meta.dir, '..', process.env.CARGO_TARGET_DIR || 'target', 'debug');
  const absent = tools.filter(tool => !existsSync(resolve(debug, `${tool}${EXE}`)));
  return absent.length ? `${absent.join(' and ')} not built: cargo build ${absent.map(tool => `-p ${tool}`).join(' ')}` : null;
};

test('package implementation filters use the supplied identities and ignore unused source text', () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-library-views-'));
  try {
    mkdirSync(resolve(app, 'node_modules/@fixture'), { recursive: true });
    symlinkSync(resolve(import.meta.dir, '../packages/fixtures/swatch'), resolve(app, 'node_modules/@fixture/swatch'), 'dir');
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "plain"\n');
    for (const target of ['macos', 'ios']) assert.deepEqual(appleImplementations(app, target, { swatch: '@fixture/swatch' }).map(b => b.extension), ['swatch']);
    assert.deepEqual(androidImplementations(app, { swatch: '@fixture/swatch' }).map(b => b.extension), ['swatch']);
    writeFileSync(resolve(app, 'app.contract'), '// "@fixture/swatch"\ncomponent Unused\n  view\n    swatch-box tint="red"\ncomponent App\n  view\n    text "plain"\n');
    assert.deepEqual(appleImplementations(app, 'macos', {}), []);
    assert.deepEqual(androidImplementations(app, {}), []);
    mkdirSync(resolve(app, 'node_modules/@exact'), { recursive: true });
    symlinkSync(resolve(import.meta.dir, '../packages/maps'), resolve(app, 'node_modules/@exact/maps'), 'dir');
    writeFileSync(resolve(app, 'app.contract'), '// exact-map\ncomponent App\n  view\n    text "plain"\n');
    assert.deepEqual([...packageConfig(app, 'web', { extensions: {} })], []);
    assert.throws(() => packageConfig(app, 'web', { extensions: { maps: '@exact/maps' } }), /maps-tiles-missing/);
  } finally { rmSync(app, { recursive: true, force: true }); }
});

test("push's Android configuration is the path of google-services.json, never required by packageConfig (LLP 1133.004.000 D6)", () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-push-config-'));
  try {
    mkdirSync(resolve(app, 'node_modules/@exact'), { recursive: true });
    symlinkSync(resolve(import.meta.dir, '../packages/push'), resolve(app, 'node_modules/@exact/push'), 'dir');
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "plain"\n');
    const extensions = { push: '@exact/push' };
    assert.deepEqual(packageConfig(app, 'android', { extensions, release: true }).get('push'), {});
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ packages: { '@exact/push': { android: { googleServices: 'ci/firebase.json' } } } }));
    assert.deepEqual(packageConfig(app, 'android', { extensions, release: true }).get('push'), { googleServices: 'ci/firebase.json' });
  } finally { rmSync(app, { recursive: true, force: true }); }
});

test('only the selected interface supplies an implementation and configuration when basenames match', () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-package-scopes-'));
  try {
    for (const scope of ['a', 'b']) {
      const dir = resolve(app, `node_modules/@${scope}/swatch`);
      cpSync(resolve(import.meta.dir, '../packages/fixtures/swatch'), dir, { recursive: true });
      for (const file of ['package.json', 'exact.json', 'apple/exact.json', 'android/exact.json', 'web/exact.json']) {
        const path = resolve(dir, file);
        writeFileSync(path, readFileSync(path, 'utf8').replaceAll('@fixture/swatch', `@${scope}/swatch`).replaceAll('swatch-box', `${scope}-box`));
      }
      const path = resolve(dir, 'exact.json'), json = JSON.parse(readFileSync(path, 'utf8'));
      json.config = { web: { key: { type: 'string', required: true } } };
      writeFileSync(path, JSON.stringify(json));
    }
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({ packages: { '@a/swatch': { web: { key: 'selected' } } } }));
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    a-box tint="red"\n');
    const extensions = { swatch: '@a/swatch' };
    assert.equal(appleImplementations(app, 'macos', extensions).length, 1);
    assert.equal(androidImplementations(app, extensions).length, 1);
    assert.ok(appleImplementations(app, 'macos', extensions)[0].sources.every(p => p.includes('/@a/swatch/')));
    assert.ok(androidImplementations(app, extensions)[0].dirs.every(p => p.includes('/@a/swatch/')));
    assert.ok(webImplementations(app, extensions).get('swatch').includes('/@a/swatch/'));
    assert.deepEqual([...packageConfig(app, 'web', { extensions })], [['swatch', { key: 'selected' }]]);
  } finally { rmSync(app, { recursive: true, force: true }); }
});

test('geofencing and background declare start=load for Android and Apple composition', () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-start-at-load-'));
  try {
    mkdirSync(resolve(app, 'node_modules/@exact'), { recursive: true });
    symlinkSync(resolve(import.meta.dir, '../packages/geofencing'), resolve(app, 'node_modules/@exact/geofencing'), 'dir');
    symlinkSync(resolve(import.meta.dir, '../packages/background'), resolve(app, 'node_modules/@exact/background'), 'dir');
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "plain"\n');
    const extensions = { geofencing: '@exact/geofencing', background: '@exact/background' };
    const android = androidImplementations(app, extensions);
    assert.deepEqual(android.filter(b => b.start).map(b => b.extension).sort(), ['background', 'geofencing']);
    for (const target of ['ios', 'macos']) {
      const apple = appleImplementations(app, target, extensions);
      assert.deepEqual(apple.filter(b => b.start).map(b => b.extension).sort(), ['background', 'geofencing']);
      const swift = composedModule(apple, false);
      assert.match(swift, /let exactStartAtLoad: \[String\] = \[[^\]]*"background"/);
      assert.match(swift, /let exactStartAtLoad: \[String\] = \[[^\]]*"geofencing"/);
    }
  } finally { rmSync(app, { recursive: true, force: true }); }
});

const impl = (manifest) => [{ extension: 'alarms', className: 'exact.alarms.AlarmsModule', manifest }];

test("alarms' fragment is allowed, unexported, and nothing beyond what it names", () => {
  const json = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/alarms/android/exact.json'), 'utf8'));
  const xml = manifestFragment(impl(json.manifest));
  assert.equal((xml.match(/android:exported="false"/g) ?? []).length, 3);
  assert.doesNotMatch(xml, /exported="true"|<provider|<uses-permission|android:process|<activity/);
  assert.match(xml, /<service android:name="exact\.alarms\.AlarmService" android:exported="false" android:directBootAware="true" android:foregroundServiceType="systemExempted" \/>/);
  assert.match(xml, /<action android:name="android\.intent\.action\.LOCKED_BOOT_COMPLETED" \/>/);
  // The alarm's own receiver has no filter: its intent is explicit.
  assert.match(xml, /<receiver android:name="exact\.alarms\.AlarmReceiver" android:exported="false" android:directBootAware="true" \/>/);
});

test("one package can declare its own POI car service and map templates", () => {
  const name = 'uz.voltai.car.VoltaiCarAppService', permission = 'androidx.car.app.MAP_TEMPLATES';
  const carAppService = { name, category: 'POI', minCarApiLevel: 1 };
  const impl = manifest => ({ extension: 'voltai', className: 'uz.voltai.car.CarModule', manifest });
  const bound = [impl({ carAppService, permissions: [permission] })];
  const xml = manifestFragment(bound);
  assert.equal((xml.match(/<service /g) ?? []).length, 1);
  assert.ok(xml.includes(`<service android:name="${name}" android:exported="true" tools:node="replace">`));
  assert.match(xml, /<action android:name="androidx\.car\.app\.CarAppService" \/>\s*<category android:name="androidx\.car\.app\.category\.POI" \/>/);
  assert.match(xml, /com\.google\.android\.gms\.car\.application" android:resource="@xml\/automotive_app_desc"/);
  assert.match(xml, /androidx\.car\.app\.minCarApiLevel" android:value="1"/);
  assert.deepEqual(fragmentPermissions(bound), [permission]);
  assert.throws(() => fragmentPermissions(bound, [permission]), /app.json host\.android\.permissions.*MAP_TEMPLATES.*only the package/i);
  assert.deepEqual(fragmentPermissions([impl({ carAppService })]), []);
  assert.throws(() => fragmentPermissions([impl({ permissions: [permission] }), ...bound]), /MAP_TEMPLATES without its own carAppService/);
  assert.throws(() => manifestFragment([...bound, impl({ carAppService: { ...carAppService, name: name + '2' } })]), /second car service.*VoltaiCarAppService2/);
  assert.throws(() => manifestFragment([impl({ carAppService, services: [{ name }] })]), /declares .* twice/);
  const fragment = row => manifestFragment([impl({ carAppService: row })]);
  assert.match(fragment({ ...carAppService, minCarApiLevel: 8 }), /minCarApiLevel" android:value="8"/);
  for (const category of ['CHARGING', 'PARKING', 'NAVIGATION']) {
    assert.throws(() => fragment({ ...carAppService, category }), new RegExp(category));
  }
  for (const level of [0, 9, 2.5, '1', null]) assert.throws(() => fragment({ ...carAppService, minCarApiLevel: level }), /minCarApiLevel/);
  assert.throws(() => fragment([carAppService, { ...carAppService, name: name + '2' }]), /second car service.*VoltaiCarAppService2/);
  for (const row of [null, [carAppService]]) assert.throws(() => fragment(row), /one service object/);
  assert.throws(() => fragment({ ...carAppService, name: 'other.Car' }), /other.Car.*uz.voltai.car/);
  assert.throws(() => fragment({ ...carAppService, validator: 'ALLOW_ALL_HOSTS_VALIDATOR' }), /validator.*ALLOW_ALL_HOSTS_VALIDATOR/);
});

test('only the translation graph defers ML Kit initialization to its first client', () => {
  const pkg = name => ({ maven: [`com.google.mlkit:${name}`] });
  assert.doesNotMatch(manifestFragment([pkg('barcode-scanning:17.3.0')]), /MlKitInitProvider/);
  assert.match(manifestFragment([pkg('translate:17.0.3')]), /MlKitInitProvider" tools:node="remove"/);
});

test('an implementation with no fragment adds nothing', () => {
  assert.equal(manifestFragment(impl(undefined)), '');
  assert.equal(manifestFragment([]), '');
});

test('speech action queries and package queries share one element and deduplicate across implementations', () => {
  const queries = [
    { action: 'android.speech.RecognitionService' },
    { package: 'com.google.android.apps.healthdata' },
    { action: 'android.intent.action.TTS_SERVICE' },
  ];
  const xml = manifestFragment([...impl({ queries: [...queries, ...queries] }), ...impl({ queries })]);
  assert.equal(xml, [
    '    <queries>',
    '        <intent><action android:name="android.speech.RecognitionService" /></intent>',
    '        <package android:name="com.google.android.apps.healthdata" />',
    '        <intent><action android:name="android.intent.action.TTS_SERVICE" /></intent>',
    '    </queries>',
  ].join('\n'));
});

test("an app's Kotlin shares the package query allow-list and merged entries", () => {
  const tts = { action: 'android.intent.action.TTS_SERVICE' };
  const mail = { action: 'android.intent.action.SENDTO', scheme: 'mailto' };
  const health = { package: 'com.google.android.apps.healthdata' };
  const xml = manifestFragment(impl({ queries: [tts, mail] }), { appQueries: [tts, health] });
  assert.equal(xml, manifestFragment(impl({ queries: [tts, health, mail] })));
  assert.match(manifestFragment([], { appQueries: [mail] }), /<intent><action android:name="android\.intent\.action\.SENDTO" \/><data android:scheme="mailto" \/><\/intent>/);
  for (const invalid of [null, {}, [null], [{}], [{ ...health, ...tts }], [{ ...tts, mimeType: '*/*' }],
    [{ package: 'com.example' }], [{ action: 'android.intent.action.MAIN' }],
    [{ ...mail, scheme: 'https' }], [{ ...mail, action: 'constructor' }], [{ ...mail, action: [mail.action] }]]) {
    assert.throws(() => manifestFragment([], { appQueries: invalid }), /app.json host\.android\.queries/);
    assert.throws(() => manifestFragment(impl({ queries: invalid })), /alarms's Android implementation/);
  }
});

test('an unlisted query action is refused with the package and action named', () => {
  assert.throws(() => manifestFragment([{
    extension: 'speech-recognition', className: 'exact.speechrecognition.SpeechRecognitionModule',
    manifest: { queries: [{ action: 'android.intent.action.MAIN' }] },
  }]), (e) => e.message.includes("speech-recognition's Android implementation") &&
    e.message.includes('android.intent.action.MAIN') && e.message.includes('not on the list'));
});

test('a query names exactly one package or action', () => {
  for (const query of [{}, null, { package: 'com.google.android.apps.healthdata', action: 'android.intent.action.TTS_SERVICE' }]) {
    assert.throws(() => manifestFragment(impl({ queries: [query] })),
      (e) => e.message.includes("alarms's Android implementation") && e.message.includes('exactly one of package or action'));
  }
});

test('androidImplementations carries the bound speech packages through manifest fragments', () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-speech-manifest-'));
  const packages = ['speech-recognition', 'speech-synthesis'];
  try {
    mkdirSync(resolve(app, 'node_modules/@exact'), { recursive: true });
    for (const name of packages) symlinkSync(resolve(import.meta.dir, '../packages', name), resolve(app, 'node_modules/@exact', name), 'dir');
    writeFileSync(resolve(app, 'app.ts'), 'import { startSpeechRecognition } from "@exact/speech-recognition";\nimport { speak } from "@exact/speech-synthesis";\n');
    const bound = androidImplementations(app, Object.fromEntries(packages.map(p => [p, `@exact/${p}`]))).sort((a, b) => a.extension.localeCompare(b.extension));
    assert.deepEqual(bound.map((b) => b.extension), packages);
    assert.deepEqual(bound.map((b) => b.manifest), [
      { queries: [{ action: 'android.speech.RecognitionService' }] },
      { queries: [{ action: 'android.intent.action.TTS_SERVICE' }] },
    ]);
    assert.ok(bound.every((b) => !Object.hasOwn(b, 'queries')));
    assert.equal(manifestFragment(bound), [
      '    <queries>',
      '        <intent><action android:name="android.speech.RecognitionService" /></intent>',
      '        <intent><action android:name="android.intent.action.TTS_SERVICE" /></intent>',
      '    </queries>',
    ].join('\n'));
    writeFileSync(resolve(app, 'app.ts'), 'export const unused = true;\n');
    assert.deepEqual(androidImplementations(app, {}), []);
  } finally { rmSync(app, { recursive: true, force: true }); }
});

test('the allow-list refuses, naming what', () => {
  const refuses = (manifest, what) => assert.throws(() => manifestFragment(impl(manifest)), (e) => e.message.includes(what) && e.message.includes("alarms's Android implementation"));
  refuses({ providers: [] }, 'names "providers"');
  refuses({ activities: [{ name: 'exact.alarms.A', actions: ['android.intent.action.MAIN'] }] }, 'android.intent.action.MAIN');
  refuses({ activities: [{ name: 'exact.alarms.A' }] }, 'no actions');
  refuses({ activities: [{ name: 'exact.alarms.A', actions: ['androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE'], exported: false }] }, '"exported"');
  refuses({ queries: [{ package: 'com.android.chrome' }] }, 'com.android.chrome');
  refuses({ aliases: [{ name: 'exact.alarms.B', targetActivity: 'exact.alarms.A', action: 'android.intent.action.VIEW_PERMISSION_USAGE', category: 'android.intent.category.HEALTH_PERMISSIONS' }] }, 'not an activity it declares');
  refuses({ receivers: [{ name: 'exact.alarms.R', actions: ['android.intent.action.PACKAGE_ADDED'] }] }, 'PACKAGE_ADDED');
  refuses({ receivers: [{ name: 'exact.alarms.R', exported: true }] }, '"exported"');
  refuses({ receivers: [{ name: 'exact.alarms.R', permission: 'x' }] }, '"permission"');
  refuses({ services: [{ name: 'exact.alarms.S', foregroundServiceType: 'location' }] }, '"location"');
  refuses({ services: [{ name: 'exact.alarms.S', process: ':ring' }] }, '"process"');
  refuses({ services: [{ name: 'dev.exact.canvas.Other' }] }, 'not a class in exact.alarms');
  refuses({ services: [{ name: 'exact.alarms.S"/><provider' }] }, 'not a class in exact.alarms');
  refuses({ services: [{ name: 'exact.alarms.S' }, { name: 'exact.alarms.S' }] }, 'twice');
});

test("health's fragment: Health Connect queried, the rationale and the usage alias exported for the system alone", () => {
  const json = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/health/android/exact.json'), 'utf8'));
  const health = [{ extension: 'health', className: 'exact.health.HealthModule', manifest: json.manifest }];
  const xml = manifestFragment(health, { privacyPolicy: 'https://example.com/privacy?a=1&b=2' });
  assert.match(xml, /^ {4}<queries>\n {8}<package android:name="com\.google\.android\.apps\.healthdata" \/>\n {4}<\/queries>\n {4}<application>/);
  assert.match(xml, /<meta-data android:name="exact\.privacy_policy" android:value="https:\/\/example\.com\/privacy\?a=1&amp;b=2" \/>/);
  assert.match(xml, /<activity android:name="exact\.health\.PrivacyPolicyActivity" android:exported="true" android:theme="@android:style\/Theme\.NoDisplay">/);
  assert.match(xml, /<activity-alias android:name="exact\.health\.ViewPermissionUsageActivity" android:exported="true" android:targetActivity="exact\.health\.PrivacyPolicyActivity" android:permission="android\.permission\.START_VIEW_PERMISSION_USAGE">/);
  assert.match(xml, /<category android:name="android\.intent\.category\.HEALTH_PERMISSIONS" \/>/);
  assert.doesNotMatch(xml, /<provider|<uses-permission|android:process/);
  // No activity, no policy carried.
  assert.doesNotMatch(manifestFragment([{ ...health[0], manifest: { queries: json.manifest.queries } }], { privacyPolicy: 'https://example.com/privacy' }), /meta-data|<application/);
});

test("device's normal permission is declared, and a runtime one refused", () => {
  const json = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/device/android/exact.json'), 'utf8'));
  const bound = [{ extension: 'device', className: 'exact.device.DeviceModule', manifest: json.manifest }];
  assert.deepEqual(fragmentPermissions(bound), ['android.permission.ACCESS_NETWORK_STATE']);
  assert.equal(manifestFragment(bound), '', 'a permission adds no component');
  assert.deepEqual(fragmentPermissions(impl(undefined)), []);
  assert.throws(() => fragmentPermissions(impl({ permissions: ['android.permission.ACCESS_FINE_LOCATION'] })), (e) => e.message.includes('ACCESS_FINE_LOCATION') && e.message.includes('normal permissions only'));
});

test("an app and its packages declare install-time permissions on one allow-list", () => {
  const capture = 'android.permission.DETECT_SCREEN_CAPTURE', network = 'android.permission.ACCESS_NETWORK_STATE';
  const bound = impl({ permissions: [capture, network] });
  assert.deepEqual(fragmentPermissions(bound, [capture, capture]), [capture, network]);
  assert.deepEqual(fragmentPermissions([], [capture]), [capture]);
  assert.deepEqual(fragmentPermissions(bound), [capture, network]);
  for (const [entry, grant, option, calls = []] of [
    ['unlisted', undefined],
    ['android.permission.RECORD_AUDIO', 'device.microphone', undefined, ['getUserMedia from @exact/media-capture', 'startSpeechRecognition from @exact/speech-recognition']],
    ['android.permission.ACCESS_COARSE_LOCATION', 'device.geolocation-approximate'],
    ['android.permission.WRITE_CALENDAR', 'device.calendar-write-only'],
    ['android.permission.CAMERA', 'device.camera', undefined, ['getUserMedia from @exact/media-capture']],
    ['android.permission.health.READ_HEALTH_DATA_HISTORY', 'device.health-read', 'android.readHealthDataHistory'],
    ['android.permission.READ_EXTERNAL_STORAGE', 'device.photos'],
    ['android.permission.SEND_SMS', undefined],
  ]) {
    assert.throws(() => fragmentPermissions([], [entry]), error =>
      [entry, 'app.json host.android.permissions', capture, network, 'grant line'].every(part => error.message.includes(part))
      && (grant ? error.message.includes(`\`${grant} purpose.<key>\``) : !error.message.includes('Use `'))
      && (!option || error.message.includes(`using ${option}`))
      && calls.every(call => error.message.includes(`with ${call}`)));
    assert.throws(() => fragmentPermissions(impl({ permissions: [entry] })), {
      message: `alarms's Android implementation: its manifest fragment asks for "${entry}", which is not on the list (LLP 1133.031 D12 item 1: normal permissions only; a runtime permission comes from a grant line)`,
    });
  }
  assert.throws(() => fragmentPermissions([], ['first-unlisted', 'second-unlisted']), /first-unlisted[\s\S]*second-unlisted/);
  for (const invalid of [null, capture, {}, [42]]) {
    assert.throws(() => fragmentPermissions([], invalid), /app.json host\.android\.permissions/);
  }
});

test("a permission refusal names the app-local package call and its grant line", () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-permission-grant-'));
  const pkg = resolve(app, 'node_modules/@fixture/video');
  const permission = 'android.permission.READ_MEDIA_VIDEO';
  try {
    mkdirSync(pkg, { recursive: true });
    writeFileSync(resolve(pkg, 'package.json'), JSON.stringify({ name: '@fixture/video', exports: './exact.json' }));
    writeFileSync(resolve(pkg, 'exact.json'), JSON.stringify({ kind: 'interface', name: '@fixture/video', grants: ['device.photos'],
      names: [{ source: 'videos', derives: { android: [permission] } }] }));
    assert.throws(() => fragmentPermissions([], [permission], app), /Use `device\.photos purpose\.<key>` with videos from @fixture\/video\.$/);
    mkdirSync(resolve(pkg, 'android'));
    writeFileSync(resolve(pkg, 'package.json'), JSON.stringify({ name: '@fixture/video', exports: { '.': './exact.json', './android': './android/exact.json' } }));
    writeFileSync(resolve(pkg, 'exact.json'), JSON.stringify({ kind: 'interface', name: '@fixture/video' }));
    writeFileSync(resolve(pkg, 'android/exact.json'), JSON.stringify({ kind: 'implementation', implements: '@fixture/video@^1.0', targets: ['android'], grants: ['device.photos'],
      names: [{ source: 'clips', derives: { android: [permission] } }] }));
    assert.throws(() => fragmentPermissions([], [permission], app), /Use `device\.photos purpose\.<key>` with clips from @fixture\/video\.$/);
    writeFileSync(resolve(pkg, 'exact.json'), '{');
    assert.throws(() => fragmentPermissions([], [permission], app), /READ_MEDIA_VIDEO.*allow-list.*DETECT_SCREEN_CAPTURE/);
  } finally { rmSync(app, { recursive: true, force: true }); }
});

test('a query with a data scheme: SENDTO mailto: and smsto: only (LLP 1133.024 D22 item 6)', () => {
  const xml = manifestFragment(impl({ queries: [{ action: 'android.intent.action.SENDTO', scheme: 'mailto' }, { action: 'android.intent.action.SENDTO', scheme: 'smsto' }] }));
  assert.match(xml, /<intent><action android:name="android\.intent\.action\.SENDTO" \/><data android:scheme="mailto" \/><\/intent>/);
  assert.match(xml, /<data android:scheme="smsto" \/>/);
  assert.throws(() => manifestFragment(impl({ queries: [{ action: 'android.intent.action.SENDTO', scheme: 'https' }] })), /not on the list/);
  assert.throws(() => manifestFragment(impl({ queries: [{ action: 'android.intent.action.VIEW', scheme: 'mailto' }] })), /not on the list/);
});

test("payments' callbacks service is exported only to Play services' binder, with Google Pay's switch", () => {
  const json = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/payments/android/exact.json'), 'utf8'));
  const payments = (manifest) => manifestFragment([{ extension: 'payments', className: 'exact.payments.PaymentsModule', manifest }]);
  const xml = payments(json.manifest);
  assert.match(xml, /<service android:name="exact\.payments\.PaymentCallbacks" android:exported="true" android:permission="com\.google\.android\.gms\.permission\.BIND_PAYMENTS_CALLBACK_SERVICE">/);
  assert.match(xml, /<action android:name="com\.google\.android\.gms\.wallet\.callback\.PAYMENT_DATA_CALLBACKS" \/>/);
  assert.match(xml, /<meta-data android:name="com\.google\.android\.gms\.wallet\.api\.enabled" android:value="true" \/>/);
  const refuses = (manifest, what) => assert.throws(() => payments(manifest), (e) => e.message.includes(what));
  refuses({ services: [{ name: 'exact.payments.S', permission: 'android.permission.BIND_JOB_SERVICE', actions: ['x'] }] }, 'BIND_JOB_SERVICE');
  refuses({ services: [{ name: 'exact.payments.S', permission: 'com.google.android.gms.permission.BIND_PAYMENTS_CALLBACK_SERVICE', actions: ['android.intent.action.MAIN'] }] }, 'does not bind');
  refuses({ metadata: [{ name: 'com.google.android.geo.API_KEY', value: 'k' }] }, 'API_KEY');
});

test('a meta-data is only a listed name with its value, both strings', () => {
  const pay = 'com.google.android.gms.wallet.api.enabled';
  const refuses = (metadata, what) => assert.throws(() => manifestFragment(impl({ metadata })), (e) => e.message.includes(what) && e.message.includes("alarms's Android implementation"));
  refuses([{ name: 'review.unknown' }], 'without a string name and one string value or resource');
  refuses([{ name: 'review.unknown', value: 'true' }], 'review.unknown');
  refuses([{ value: 'true' }], 'without a string name and one string value or resource');
  refuses([{ name: pay }], 'without a string name and one string value or resource');
  refuses([{ name: pay, value: true }], 'without a string name and one string value or resource');
  refuses([{ name: pay, value: 'false' }], 'not on the list');
  refuses([{ name: 'a"/><provider android:name="x', value: 'true' }], 'not on the list');
  refuses([{ name: '__proto__', value: 'true' }], 'not on the list');
  refuses([null], 'without a string name and one string value or resource');
  refuses([7], 'without a string name and one string value or resource');
  assert.match(manifestFragment(impl({ metadata: [{ name: pay, value: 'true' }] })), /<meta-data android:name="com\.google\.android\.gms\.wallet\.api\.enabled" android:value="true" \/>/);
  // A resource is its own field: never a value's text, and never both.
  const icon = 'com.google.firebase.messaging.default_notification_icon';
  refuses([{ name: icon, value: '@drawable/exact_notification' }], 'not on the list');
  refuses([{ name: icon, resource: '@drawable/other' }], 'not on the list');
  refuses([{ name: pay, resource: 'true' }], 'not on the list');
  refuses([{ name: icon, resource: '@drawable/exact_notification', value: 'x' }], 'one string value or resource');
  assert.match(manifestFragment(impl({ metadata: [{ name: icon, resource: '@drawable/exact_notification' }] })), /<meta-data android:name="com\.google\.firebase\.messaging\.default_notification_icon" android:resource="@drawable\/exact_notification" \/>/);
});

test("Firebase's messaging service is unexported for its own receiver, and its start-up provider is removed (LLP 1133.004.000 D6)", () => {
  const push = (manifest) => manifestFragment([{ extension: 'push', className: 'exact.push.PushModule', manifest }]);
  const service = { name: 'exact.push.PushService', actions: ['com.google.firebase.MESSAGING_EVENT'] };
  // The push package's own fragment.
  const xml = push(JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/push/android/exact.json'), 'utf8')).manifest);
  assert.equal(xml, ['    <application>',
    '        <service android:name="exact.push.PushService" android:exported="false">', '            <intent-filter>',
    '                <action android:name="com.google.firebase.MESSAGING_EVENT" />', '            </intent-filter>', '        </service>',
    '        <meta-data android:name="firebase_messaging_auto_init_enabled" android:value="false" />',
    '        <meta-data android:name="firebase_messaging_installation_id_enabled" android:value="false" />',
    '        <meta-data android:name="com.google.firebase.messaging.default_notification_channel_id" android:value="default" />',
    '        <meta-data android:name="com.google.firebase.messaging.default_notification_icon" android:resource="@drawable/exact_notification" />',
    '        <provider android:name="com.google.firebase.provider.FirebaseInitProvider" tools:node="remove" />',
    '    </application>'].join('\n'));
  const refuses = (manifest, what) => assert.throws(() => push(manifest), (e) => e.message.includes(what) && e.message.includes("push's Android implementation"));
  refuses({ services: [{ ...service, actions: ['android.intent.action.MAIN'] }] }, 'not one library');
  refuses({ services: [{ ...service, actions: [...service.actions, ...service.actions] }] }, 'not one library');
  refuses({ services: [{ ...service, actions: [] }] }, 'not one library');
  refuses({ services: [{ ...service, directBootAware: true }] }, 'direct boot');
  refuses({ services: [{ ...service, foregroundServiceType: 'systemExempted' }] }, 'foreground type');
  refuses({ services: [{ ...service, name: 'com.google.firebase.messaging.FirebaseMessagingService' }] }, 'not a class in exact.push');
  refuses({ metadata: [{ name: 'firebase_messaging_auto_init_enabled', value: 'true' }] }, 'not on the list');
  refuses({ metadata: [{ name: 'firebase_messaging_installation_id_enabled', value: 'true' }] }, 'not on the list');
  // A package that declares no such service removes no provider.
  assert.doesNotMatch(push({ services: [{ name: 'exact.push.Other' }] }), /provider/);
});

test('withCallsPush wires standalone FCM without @exact/push and shares PushService when @exact/push is bound (LLP 1133.033 D12)', async () => {
  const { CALLS_PUSH_MAVEN, callsRosterOverrides, withCallsPush } = await import('./android-manifest.mjs');
  const callsPkg = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/calls/android/exact.json'), 'utf8'));
  const pushPkg = JSON.parse(readFileSync(resolve(import.meta.dir, '../packages/push/android/exact.json'), 'utf8'));
  const callsImpl = {
    extension: 'calls',
    className: callsPkg.class,
    dirs: [resolve(import.meta.dir, '../packages/calls/android')],
    maven: callsPkg.maven,
    manifest: callsPkg.manifest,
  };
  const pushImpl = {
    extension: 'push',
    className: pushPkg.class,
    dirs: [resolve(import.meta.dir, '../packages/push/android')],
    maven: pushPkg.maven,
    manifest: pushPkg.manifest,
  };

  // Without `device.calls-push`: no Firebase coordinates or messaging service added.
  const withoutPush = withCallsPush([callsImpl], false);
  assert.deepEqual(withoutPush[0].maven, callsPkg.maven);
  assert.equal(withoutPush[0].dirs.length, 1);
  assert.deepEqual(callsRosterOverrides(withoutPush), [
    '    override val callsCarrier: dev.exact.canvas.CallsPushCarrier = exact.calls.CallsCarrier',
  ]);

  // With `device.calls-push` and NO `@exact/push`: adds android-push/, Firebase Maven, CallsPushService, and dev.exact.calls_push.
  const standalone = withCallsPush([callsImpl], true);
  assert.ok(standalone[0].dirs.some(d => d.endsWith('/packages/calls/android-push')));
  for (const coord of CALLS_PUSH_MAVEN) assert.ok(standalone[0].maven.includes(coord));
  const standaloneXml = manifestFragment(standalone);
  assert.match(standaloneXml, /<service android:name="exact\.calls\.CallsPushService" android:exported="false">/);
  assert.match(standaloneXml, /<action android:name="com\.google\.firebase\.MESSAGING_EVENT" \/>/);
  assert.match(standaloneXml, /<meta-data android:name="dev\.exact\.calls_push" android:value="true" \/>/);
  assert.match(standaloneXml, /<provider android:name="com\.google\.firebase\.provider\.FirebaseInitProvider" tools:node="remove" \/>/);
  assert.deepEqual(callsRosterOverrides(standalone), [
    '    override val callsCarrier: dev.exact.canvas.CallsPushCarrier = exact.calls.CallsCarrier',
    '    override val callsPushToken: dev.exact.canvas.CallsPushTokenProvider = exact.calls.CallsFcm',
  ]);

  // With BOTH `@exact/push` AND `device.calls-push`: keeps PushService as the sole MESSAGING_EVENT service.
  const shared = withCallsPush([callsImpl, pushImpl], true);
  const sharedXml = manifestFragment(shared);
  assert.equal(sharedXml.match(/com\.google\.firebase\.MESSAGING_EVENT/g)?.length, 1);
  assert.match(sharedXml, /exact\.push\.PushService/);
  assert.doesNotMatch(sharedXml, /exact\.calls\.CallsPushService/);
  assert.match(sharedXml, /<meta-data android:name="dev\.exact\.calls_push" android:value="true" \/>/);
});

test('app and package Maven coordinates share validation and refuse conflicting versions by owner', async () => {
  const { mavenCoordinates } = await import('./agent-android.mjs');
  const dir = resolve(tmpdir(), 'maps');
  const app = maven => ({ name: 'maps', dir, manifest: { host: { android: { maven } } } });
  const bound = [{ extension: 'camera', mavenSource: '/packages/camera/android/exact.json', maven: ['g:camera:1', 'g:shared:2'] }];
  assert.deepEqual(mavenCoordinates(app(undefined), []), []);
  assert.deepEqual(mavenCoordinates(app(['g:own:1']), []), ['g:own:1']);
  assert.deepEqual(mavenCoordinates(app(['g:own:1', 'g:shared:2', 'g:own:1']), bound), ['g:camera:1', 'g:own:1', 'g:shared:2']);
  assert.deepEqual(mavenCoordinates({ dir, manifest: {} }, bound), ['g:camera:1', 'g:shared:2']);
  assert.throws(() => mavenCoordinates(app(['g:shared:3']), bound), error => {
    for (const text of ['g:shared:2', 'g:shared:3', resolve(dir, 'app.json'), '/packages/camera/android/exact.json']) assert.ok(error.message.includes(text), error.message);
    return true;
  });
  assert.throws(() => mavenCoordinates(app(['g:own:1', 'g:own:2']), []), /g:own:1.*g:own:2/);
  assert.throws(() => mavenCoordinates(app([]), [...bound, { extension: 'other', mavenSource: '/packages/other/android/exact.json', maven: ['g:shared:3'] }]), /camera.*other/);
  for (const maven of [null, 'g:a:1', [12], ['g:a'], ['g:a:+'], ['g:a:1.+'], ['g:a:[1,2)'], ['g:a:latest.release'],
    ['g:a:LATEST'], ['g:a:RELEASE'], ['g:a:1-SNAPSHOT'], ['g:a:1:classifier'], ['g:a:1@aar'], ['https://repo/g:a:1'], ['g:a:1\n']]) {
    assert.throws(() => mavenCoordinates(app(maven), []), /app.json.*maven/, JSON.stringify(maven));
    assert.throws(() => mavenCoordinates(app([]), [{ ...bound[0], maven }]), /camera.*maven/, JSON.stringify(maven));
  }
});

test('the Android package reader preserves Maven declarations and names their source', async () => {
  const { mavenCoordinates } = await import('./agent-android.mjs');
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-package-maven-'));
  try {
    const pkg = resolve(dir, 'node_modules/@fixture/swatch');
    cpSync(resolve(import.meta.dir, '../packages/fixtures/swatch'), pkg, { recursive: true });
    const path = resolve(pkg, 'android/exact.json'), declaration = JSON.parse(readFileSync(path, 'utf8'));
    const app = { dir, manifest: { host: { android: { maven: ['g:shared:2'] } } } };
    for (const maven of [['g:shared:2'], ['g:shared:3'], 'g:shared:2', null]) {
      writeFileSync(path, JSON.stringify({ ...declaration, maven }));
      const bound = androidImplementations(dir, { swatch: '@fixture/swatch' });
      assert.equal(bound[0].mavenSource, path);
      if (Array.isArray(maven) && maven[0] === 'g:shared:2') assert.deepEqual(mavenCoordinates(app, bound), maven);
      else assert.throws(() => mavenCoordinates(app, bound), error => error.message.includes(path));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('Android auth filters schemes but retains complete callback endpoints', async () => {
  const { withAuthCallbacks } = await import('./android-manifest.mjs');
  const xml = withAuthCallbacks('', ['app.test:/oauth', 'app.test:/other', 'second.test://host/cb',
    'https://app.test/auth/return', 'https://app.test/.exact/auth/callback', 'http://127.0.0.1/cb']);
  assert.equal((xml.match(/<intent-filter(?: android:autoVerify="true")?>/g) ?? []).length, 3);
  assert.match(xml, /<intent-filter android:autoVerify="true">[\s\S]*android:host="app.test"[\s\S]*android:path="\/auth\/return"/);
  assert.match(xml, /android:scheme="app.test"/);
  assert.match(xml, /android:scheme="second.test"/);
  const endpoints = xml.match(/dev.exact.auth.callbacks" android:value="([^"]+)"/);
  assert.deepEqual(JSON.parse(endpoints?.[1].replaceAll('&quot;', '"')), ['app.test:/oauth', 'app.test:/other', 'second.test://host/cb', 'https://app.test/auth/return']);
  assert.match(xml, /android.intent.category.BROWSABLE/);
  assert.match(xml, /android:launchMode="singleTask"/);
  assert.equal((xml.match(/<queries>/g) ?? []).length, 1);
  assert.match(xml, /android.support.customtabs.action.CustomTabsService/);
  assert.doesNotMatch(xml, /127.0.0.1/);
  assert.doesNotMatch(xml, /\.exact\/auth\/callback/);
  for (const path of ['/.exact/auth/callback', '/%2Eexact/auth/callback', '/site/%2eexact/auth%2Fcallback']) {
    assert.equal(withAuthCallbacks('unchanged', [`https://app.test${path}`]), 'unchanged', path);
  }
  assert.match(withAuthCallbacks('', ['https://app.test/return%20here']), /android:path="\/return here"/);
  assert.match(withAuthCallbacks('', ['https://app.test/cb']), /android:autoVerify="true"/);
  assert.equal(withAuthCallbacks('unchanged', ['http://127.0.0.1/cb']), 'unchanged');
  const { androidShareActivity } = await import('./share-target.mjs');
  const { withMetaData } = await import('./android-manifest.mjs');
  const shared = withMetaData('', androidShareActivity({ action: '/share', params: { text: 'text' } }));
  const withShare = withAuthCallbacks(shared, ['app.test:/cb']);
  assert.match(withShare, /dev.exact.auth.callbacks/);
  assert.match(withShare, /android.intent.action.SEND/);
  assert.equal((withShare.match(/<activity /g) ?? []).length, 1);
});

// A deployed web app grants its host.web.authCallback as an auth.callback: an App Link for it took the browser popup's
// return into the installed app.
test("Android registers no App Link for the app's configured web callback, only for its native ones", async () => {
  const { withAuthCallbacks } = await import('./android-manifest.mjs');
  const manifest = { app: { origin: 'https://app.test' }, host: { web: { authCallback: '/oauth/callback' } } };
  const xml = withAuthCallbacks('', ['https://app.test/oauth/callback', 'https://app.test/native/return'], manifest);
  assert.match(xml, /android:path="\/native\/return"/);
  assert.doesNotMatch(xml, /oauth\/callback/);
  assert.equal(withAuthCallbacks('unchanged', ['https://app.test/oauth/callback'], manifest), 'unchanged');
  // The same path on another origin is that origin's native callback.
  assert.match(withAuthCallbacks('', ['https://auth.test/oauth/callback'], manifest), /android:path="\/oauth\/callback"/);
});

test.each(['https://app.test/auth/return', 'app.test:/oauth'])(
  'auth browser queries share the package queries element for %s', async (callback) => {
    const { withAuthCallbacks } = await import('./android-manifest.mjs');
    const fragment = manifestFragment(impl({ queries: [
      { package: 'com.google.android.apps.healthdata' },
      { action: 'android.speech.RecognitionService' },
    ] }));
    const xml = withAuthCallbacks(fragment, [callback]);
    assert.equal((xml.match(/<queries>/g) ?? []).length, 1);
    const queries = xml.match(/<queries>([\s\S]*?)<\/queries>/)?.[1] ?? '';
    assert.match(queries, /<package android:name="com.google.android.apps.healthdata" \/>/);
    assert.match(queries, /<intent><action android:name="android.speech.RecognitionService" \/><\/intent>/);
    assert.match(queries, /<intent><action android:name="android.support.customtabs.action.CustomTabsService" \/><\/intent>/);
    assert.match(queries, /<intent><action android:name="android.intent.action.VIEW" \/><category android:name="android.intent.category.BROWSABLE" \/><data android:scheme="https" \/><\/intent>/);
  },
);

test('Android registers each custom protocol_handlers scheme on the one activity (LLP 1038 D8)', async () => {
  const { androidProtocolHandlers, withProtocolHandlers, withAuthCallbacks, withMetaData } = await import('./android-manifest.mjs');
  const manifest = { protocol_handlers: [{ protocol: 'SSControl', url: '/open?u=%s' }, { protocol: 'packaged', url: '/p?u=%s', distribution_only: true },
    { protocol: 'http', url: '/w?u=%s' }, { protocol: 'https', url: '/w?u=%s' }] };
  // Never the web's pair; a packaged-only scheme only in a production build; schemes lowercased, as Android matches them.
  assert.deepEqual(androidProtocolHandlers(manifest), [{ protocol: 'sscontrol', url: '/open?u=%s' }]);
  assert.deepEqual(androidProtocolHandlers(manifest, true).map((h) => h.protocol), ['sscontrol', 'packaged']);
  assert.equal(withProtocolHandlers('unchanged', {}), 'unchanged');
  const xml = withProtocolHandlers('', { ...manifest, host: { android: { urlSchemes: ['Notes', 'notes'] } } });
  assert.equal((xml.match(/android:scheme="notes"/g) ?? []).length, 1);
  assert.match(xml, /android:scheme="Notes"/);
  const direct = withProtocolHandlers('', { host: { android: { urlSchemes: ['notes'] } } });
  assert.match(direct, /android:scheme="notes"/);
  assert.doesNotMatch(direct, /dev.exact.protocol_handlers/);
  assert.equal((xml.match(/<activity /g) ?? []).length, 1);
  assert.match(xml, /android:launchMode="singleTask"/);
  assert.match(xml, /<category android:name="android.intent.category.BROWSABLE" \/>\n\s*<data android:scheme="sscontrol" \/>/);
  assert.doesNotMatch(xml, /android:scheme="http|packaged/);
  const handlers = xml.match(/dev.exact.protocol_handlers" android:value="([^"]+)"/);
  assert.deepEqual(JSON.parse(handlers?.[1].replaceAll('&quot;', '"')), [{ protocol: 'sscontrol', url: '/open?u=%s' }]);
  // A share target, a handler and an auth callback of the same scheme: one activity, the scheme filtered once.
  const { androidShareActivity } = await import('./share-target.mjs');
  const all = withAuthCallbacks(withProtocolHandlers(withMetaData('', androidShareActivity({ action: '/share', params: { text: 'text' } })), { protocol_handlers: [{ protocol: 'app.test', url: '/open?u=%s' }] }), ['app.test:/cb', 'other.test:/cb']);
  assert.equal((all.match(/<activity /g) ?? []).length, 1);
  assert.equal((all.match(/android:scheme="app.test"/g) ?? []).length, 1);
  assert.match(all, /android:scheme="other.test"/);
  assert.match(all, /dev.exact.auth.callbacks/);
  assert.match(all, /android.intent.action.SEND/);
});

test('transfer fragments name only WorkManager dataSync and a protected package job', () => {
  const impl = { extension: 'background-transfer', className: 'exact.backgroundtransfer.Module', manifest: {
    services: [{ name: 'androidx.work.impl.foreground.SystemForegroundService', foregroundServiceType: 'dataSync' },
      { name: 'exact.backgroundtransfer.TransferJob', permission: 'android.permission.BIND_JOB_SERVICE' }],
    permissions: ['android.permission.RUN_USER_INITIATED_JOBS', 'android.permission.FOREGROUND_SERVICE', 'android.permission.FOREGROUND_SERVICE_DATA_SYNC'],
  } };
  const xml = manifestFragment([impl]);
  expect(xml).toContain('android:foregroundServiceType="dataSync" tools:node="merge"');
  expect(xml).toContain('android:exported="false" android:permission="android.permission.BIND_JOB_SERVICE"');
  expect(fragmentPermissions([impl])).toEqual(impl.manifest.permissions);
  for (const service of [
    { name: 'androidx.work.impl.foreground.SystemForegroundService' },
    { name: 'androidx.work.impl.foreground.SystemForegroundService', foregroundServiceType: 'camera' },
    { name: 'androidx.work.impl.foreground.SystemForegroundService', foregroundServiceType: 'dataSync', directBootAware: true },
    { name: 'other.library.Service', foregroundServiceType: 'dataSync' },
    { name: 'exact.backgroundtransfer.TransferJob', permission: 'android.permission.BIND_JOB_SERVICE', directBootAware: true },
  ]) expect(() => manifestFragment([{ ...impl, manifest: { services: [service] } }])).toThrow();
});

test('background transfers export only their imported Android implementation', () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-transfer-export-'));
  try {
    mkdirSync(resolve(app, 'node_modules/@exact'), { recursive: true });
    symlinkSync(resolve(import.meta.dir, '../packages/background-transfer'), resolve(app, 'node_modules/@exact/background-transfer'), 'dir');
    writeFileSync(resolve(app, 'app.contract'), 'component App\n  view\n    text "plain"\n');
    assert.deepEqual(androidImplementations(app, {}), []);
    const bound = androidImplementations(app, { 'background-transfer': '@exact/background-transfer' });
    assert.equal(bound.length, 1);
    assert.equal(bound[0].className, 'exact.backgroundtransfer.BackgroundTransferModule');
    assert.deepEqual(bound[0].maven, ['androidx.work:work-runtime:2.12.0']);
    assert.ok(fragmentPermissions(bound).includes('android.permission.RUN_USER_INITIATED_JOBS'));
    assert.ok(!fragmentPermissions(bound).includes('android.permission.POST_NOTIFICATIONS'));
    const fragment = manifestFragment(bound);
    assert.match(fragment, /exact\.backgroundtransfer\.TransferJob.*android:permission="android.permission.BIND_JOB_SERVICE"/);
    assert.match(fragment, /SystemForegroundService.*android:foregroundServiceType="dataSync"/);
    assert.match(fragment, /exact\.backgroundtransfer\.TransferBoot/);
    assert.match(fragment, /android.intent.action.BOOT_COMPLETED/);
    assert.match(fragment, /android.intent.action.MY_PACKAGE_REPLACED/);
  } finally { rmSync(app, { recursive: true, force: true }); }
});

test('NORMAL_PERMISSIONS admits MODIFY_AUDIO_SETTINGS', () => {
  const impl = { extension: 'audio', className: 'exact.audio.Module', manifest: { permissions: ['android.permission.MODIFY_AUDIO_SETTINGS'] } };
  expect(fragmentPermissions([impl])).toEqual(['android.permission.MODIFY_AUDIO_SETTINGS']);
  expect(manifestFragment([impl])).toBe('');
});

test('package-private unexported activities emit fixed translucent/opaque entries and stay isolated from rationale/aliases (LLP 1133.030 D9)', () => {
  const checkout = (manifest, opts) => manifestFragment([{ extension: 'checkout', className: 'com.acme.checkout.CheckoutModule', manifest }], opts);
  // Default theme is translucent (`@style/ExactTranslucent`), unexported, no intent filter, tools:node="replace".
  assert.equal(checkout({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: true }] }, { privacyPolicy: 'https://example.com/privacy' }), [
    '    <application>',
    '        <activity android:name="com.acme.checkout.SheetActivity" android:exported="false" android:theme="@style/ExactTranslucent" tools:node="replace" />',
    '    </application>',
  ].join('\n'));
  // Explicit translucent and opaque themes.
  const both = checkout({
    activities: [
      { name: 'com.acme.checkout.SheetActivity', private: true, theme: 'translucent' },
      { name: 'com.acme.checkout.ScreenActivity', private: true, theme: 'opaque' },
    ],
  }, { privacyPolicy: 'https://example.com/privacy' });
  assert.match(both, /<activity android:name="com\.acme\.checkout\.SheetActivity" android:exported="false" android:theme="@style\/ExactTranslucent" tools:node="replace" \/>/);
  assert.match(both, /<activity android:name="com\.acme\.checkout\.ScreenActivity" android:exported="false" android:theme="@style\/ExactLaunch" tools:node="replace" \/>/);
  assert.doesNotMatch(both, /exact\.privacy_policy|exported="true"|<intent-filter/);

  // Coexistence with a rationale activity: only the rationale activity triggers `exact.privacy_policy` and can be an alias target.
  const mixed = checkout({
    activities: [
      { name: 'com.acme.checkout.SheetActivity', private: true },
      { name: 'com.acme.checkout.RationaleActivity', actions: ['androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE'] },
    ],
    aliases: [{
      name: 'com.acme.checkout.UsageAlias',
      targetActivity: 'com.acme.checkout.RationaleActivity',
      action: 'android.intent.action.VIEW_PERMISSION_USAGE',
      category: 'android.intent.category.HEALTH_PERMISSIONS',
    }],
  }, { privacyPolicy: 'https://example.com/privacy' });
  assert.match(mixed, /<meta-data android:name="exact\.privacy_policy" android:value="https:\/\/example\.com\/privacy" \/>/);
  assert.match(mixed, /<activity android:name="com\.acme\.checkout\.SheetActivity" android:exported="false" android:theme="@style\/ExactTranslucent" tools:node="replace" \/>/);
  assert.match(mixed, /<activity android:name="com\.acme\.checkout\.RationaleActivity" android:exported="true" android:theme="@android:style\/Theme\.NoDisplay">/);

  const refuses = (manifest, what) => assert.throws(() => checkout(manifest), (e) => e.message.includes(what) && e.message.includes("checkout's Android implementation"));
  // Bare activity without `actions` or `private: true` stays refused.
  refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity' }] }, 'no actions');
  // Non-true `private` values are refused.
  for (const bad of [false, 'true', 1, null]) {
    refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: bad }] }, 'private=');
  }
  // Private activity forbids `actions` (even empty).
  refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: true, actions: [] }] }, 'takes no intent filter');
  refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: true, actions: ['androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE'] }] }, 'takes no intent filter');
  // Theme allow-list enforcement and refusal on rationale activities.
  for (const theme of ['dark', '@style/AppCompat', '', null, 1, '__proto__']) {
    refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: true, theme }] }, 'not on the list');
  }
  refuses({ activities: [{ name: 'com.acme.checkout.RationaleActivity', actions: ['androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE'], theme: 'translucent' }] }, 'only a private activity names a theme');
  // Disallowed attributes on private activities.
  for (const extra of [
    { exported: true }, { exported: false }, { process: ':sheet' }, { launchMode: 'singleTask' },
    { taskAffinity: '' }, { configChanges: 'orientation' }, { directBootAware: true }, { permission: 'x' },
  ]) {
    const key = Object.keys(extra)[0];
    refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: true, ...extra }] }, `"${key}"`);
  }
  // Namespace (exact package, rejecting subpackages and lookalike prefixes) and duplicate enforcement.
  refuses({ activities: [{ name: 'other.pkg.SheetActivity', private: true }] }, 'not a class in com.acme.checkout');
  refuses({ activities: [{ name: 'com.acme.checkout.sub.SheetActivity', private: true }] }, 'not a class in com.acme.checkout');
  refuses({ activities: [{ name: 'com.acme.checkout2.SheetActivity', private: true }] }, 'not a class in com.acme.checkout');
  assert.throws(() => checkout({ carAppService: { name: 'com.acme.checkout.sub.Car', category: 'POI', minCarApiLevel: 1 } }), /must name a class in com\.acme\.checkout/);
  assert.throws(() => checkout({ carAppService: { name: 'com.acme.checkout2.Car', category: 'POI', minCarApiLevel: 1 } }), /must name a class in com\.acme\.checkout/);
  refuses({ activities: [{ name: 'com.acme.checkout.SheetActivity', private: true }, { name: 'com.acme.checkout.SheetActivity', private: true }] }, 'twice');
  refuses({ activities: [{ name: 'com.acme.checkout.Same', private: true }], services: [{ name: 'com.acme.checkout.Same' }] }, 'twice');
  // Inherited prototype keys are refused as fragment kinds and ignored on activity entries.
  refuses({ constructor: [] }, 'names "constructor"');
  const inheritedPrivate = Object.assign(Object.create({ private: true }), { name: 'com.acme.checkout.SheetActivity' });
  refuses({ activities: [inheritedPrivate] }, 'no actions');
  // WorkManager's deduplication exception never hides a collision with a non-service component in either order.
  const wm = 'androidx.work.impl.foreground.SystemForegroundService';
  const wmActivity = { extension: 'wm-act', className: 'androidx.work.impl.foreground.Module', manifest: { activities: [{ name: wm, private: true }] } };
  const wmService = { extension: 'wm-svc', className: 'exact.transfer.Module', manifest: { services: [{ name: wm, foregroundServiceType: 'dataSync' }] } };
  assert.throws(() => manifestFragment([wmActivity, wmService]), /twice/);
  assert.throws(() => manifestFragment([wmService, wmActivity]), /twice/);
  assert.equal((manifestFragment([wmService, wmService]).match(/SystemForegroundService/g) ?? []).length, 1);
  // An exported `<activity-alias>` cannot target a private activity.
  refuses({
    activities: [{ name: 'com.acme.checkout.SheetActivity', private: true }],
    aliases: [{
      name: 'com.acme.checkout.UsageAlias',
      targetActivity: 'com.acme.checkout.SheetActivity',
      action: 'android.intent.action.VIEW_PERMISSION_USAGE',
      category: 'android.intent.category.HEALTH_PERMISSIONS',
    }],
  }, 'not an activity it declares');
  // Non-object entry in activities list.
  refuses({ activities: [null] }, 'not an object');
});

test('HTTPS auth callbacks containing $\' compose literally beside a private activity', async () => {
  const { withAuthCallbacks } = await import('./android-manifest.mjs');
  const fragment = manifestFragment([{
    extension: 'checkout', className: 'com.acme.checkout.CheckoutModule',
    manifest: { activities: [{ name: 'com.acme.checkout.SheetActivity', private: true }] },
  }]);
  const xml = withAuthCallbacks(fragment, ["https://app.test/cb/$'/done"]);
  assert.equal((xml.match(/<\/application>/g) ?? []).length, 1);
  assert.ok(xml.includes(`android:path="/cb/$'/done"`));
  assert.ok(xml.includes('android:name="com.acme.checkout.SheetActivity"'));
});

test('Android backup rules use tools:replace and compose host.android.backupExclude without dropping exact-presence/ (LLP 1133.010 D6)', async () => {
  const { androidHostMetadata, backupExcludeArgs, backupExcludeProblems, backupRulesXml, fragmentBackupExcludes } = await import('./android-manifest.mjs');
  const { readManifest } = await import('./app.mjs');
  const { withVendorReach } = await import('./install-page.mjs');

  const baseManifest = readFileSync(resolve(import.meta.dir, '../host/android/app/src/main/AndroidManifest.xml'), 'utf8');
  assert.match(baseManifest, /android:name="android\.permission\.ACCESS_NETWORK_STATE"/);
  assert.match(baseManifest, /xmlns:tools="http:\/\/schemas\.android\.com\/tools"/);
  assert.match(baseManifest, /tools:replace="android:fullBackupContent,android:dataExtractionRules"/);
  assert.match(baseManifest, /android:fullBackupContent="@xml\/exact_backup"/);
  assert.match(baseManifest, /android:dataExtractionRules="@xml\/exact_data_extraction"/);

  const bound = [{
    extension: 'attribution',
    className: 'com.acme.attribution.AttributionModule',
    manifest: { backupExclude: [{ domain: 'sharedpref', path: 'appsflyer-data.xml' }] },
  }];
  assert.equal(manifestFragment(bound), '');

  const dir = mkdtempSync(resolve(tmpdir(), 'exact-backup-exclude-'));
  try {
    const out = resolve(dir, 'build');
    assert.deepEqual(backupExcludeArgs([], [], out), []);
    assert.deepEqual(backupExcludeArgs([], [{ domain: 'file', path: 'exact-presence/' }], out), []);

    const args = backupExcludeArgs(bound, [
      { domain: 'database', path: 'local.db' },
      { domain: 'sharedpref', path: 'appsflyer-data.xml' },
      { domain: 'file', path: 'exact-presence/' },
      { domain: 'root', path: '.' },
    ], out);
    assert.deepEqual(args, [`-PbackupResDir=${resolve(out, 'backup/res')}`]);
    const backup = readFileSync(resolve(out, 'backup/res/xml/exact_backup.xml'), 'utf8');
    const extraction = readFileSync(resolve(out, 'backup/res/xml/exact_data_extraction.xml'), 'utf8');
    assert.equal(backup, [
      '<?xml version="1.0" encoding="utf-8"?>',
      '<full-backup-content>',
      '    <exclude domain="file" path="exact-presence/" />',
      '    <exclude domain="database" path="local.db" />',
      '    <exclude domain="root" path="." />',
      '    <exclude domain="sharedpref" path="appsflyer-data.xml" />',
      '</full-backup-content>',
      '',
    ].join('\n'));
    assert.equal(extraction, [
      '<?xml version="1.0" encoding="utf-8"?>',
      '<data-extraction-rules>',
      '    <cloud-backup>',
      '        <exclude domain="file" path="exact-presence/" />',
      '        <exclude domain="database" path="local.db" />',
      '        <exclude domain="root" path="." />',
      '        <exclude domain="sharedpref" path="appsflyer-data.xml" />',
      '    </cloud-backup>',
      '    <device-transfer>',
      '        <exclude domain="file" path="exact-presence/" />',
      '        <exclude domain="database" path="local.db" />',
      '        <exclude domain="root" path="." />',
      '        <exclude domain="sharedpref" path="appsflyer-data.xml" />',
      '    </device-transfer>',
      '</data-extraction-rules>',
      '',
    ].join('\n'));
    // Removing exclusions clears stale generated resources.
    assert.deepEqual(backupExcludeArgs([], [], out), []);
    assert.equal(backupRulesXml([]).backup.includes('path="exact-presence/"'), true);

    assert.deepEqual(
      androidHostMetadata({ backupExclude: [{ domain: 'sharedpref', path: 'b.xml' }, { domain: 'file', path: 'exact-presence/' }, { domain: 'database', path: 'a.db' }] }),
      androidHostMetadata({ backupExclude: [{ domain: 'database', path: 'a.db' }, { domain: 'sharedpref', path: 'b.xml' }] }),
    );
    assert.deepEqual(androidHostMetadata({ backupExclude: [{ domain: 'file', path: 'exact-presence/' }] }), {});

    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'BackupApp',
      app: { id: 'dev.exact.backup', name: 'BackupApp' },
      host: { android: { backupExclude: [{ domain: 'sharedpref', path: 'appsflyer-data.xml' }, { domain: 'external', path: 'cache/' }] } },
    }));
    const manifest = readManifest(dir, 'backup');
    assert.equal(manifest.host.android.backupExclude.length, 2);
    assert.deepEqual(withVendorReach([], manifest).map(r => r.grant), ['Android backup exclusions']);
    assert.equal(withVendorReach(null, manifest), null);

    for (const bad of [
      { domain: 'cache', path: 'x' },
      { domain: 'file', path: '' },
      { domain: 'file', path: '/etc/passwd' },
      { domain: 'file', path: '../secret' },
      { domain: 'file', path: 'a/../b' },
      { domain: 'file', path: 'a\\b' },
      { domain: 'file', path: 'a"b' },
      { domain: 'file', path: 'a\nb' },
      { domain: 'file', path: 'x', extra: true },
      null,
    ]) {
      assert.ok(backupExcludeProblems([bad]).length > 0, `expected refusal for ${JSON.stringify(bad)}`);
    }
    const inherited = Object.assign(Object.create({ domain: 'file' }), { path: 'x' });
    assert.ok(backupExcludeProblems([inherited]).length > 0);
    assert.throws(() => fragmentBackupExcludes([{ extension: 'bad', className: 'com.acme.bad.Mod', manifest: { backupExclude: [{ domain: 'file', path: '../x' }] } }]), /bad's Android implementation/);
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'BackupApp',
      app: { id: 'dev.exact.backup', name: 'BackupApp' },
      host: { android: { backupExclude: [{ domain: 'file', path: '../x' }] } },
    }));
    assert.throws(() => readManifest(dir, 'backup'), /backupExclude/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('host.android.removeProviders removes third-party AAR providers and refuses protected ones (LLP 1133.030 D9)', async () => {
  const { androidHostMetadata, removeProviderProblems } = await import('./android-manifest.mjs');
  const { readManifest } = await import('./app.mjs');
  const { withVendorReach } = await import('./install-page.mjs');

  const sentry = ['io.sentry.android.core.SentryPerformanceProvider', 'io.sentry.android.core.SentryInitProvider'];
  const xml = manifestFragment(
    [{ extension: 'obs', className: 'exact.obs.ObsModule', manifest: { removeProviders: ['io.sentry.android.core.SentryInitProvider'] } }],
    { appRemoveProviders: sentry },
  );
  assert.equal(xml, [
    '    <application>',
    '        <provider android:name="io.sentry.android.core.SentryInitProvider" tools:node="remove" />',
    '        <provider android:name="io.sentry.android.core.SentryPerformanceProvider" tools:node="remove" />',
    '    </application>',
  ].join('\n'));

  const bound = [{ extension: 'checkout', className: 'com.acme.checkout.CheckoutModule' }];
  for (const bad of [
    'dev.exact.canvas.Files',
    'dev.exact.app.AnyProvider',
    'android.content.SomeProvider',
    'androidx.startup.InitializationProvider',
    'com.acme.checkout.OwnProvider',
    'SentryInitProvider',
    '.SentryInitProvider',
    'io.sentry..Bad',
    'io.sentry.Bad" />',
    '',
  ]) {
    assert.ok(removeProviderProblems([bad], bound).length > 0, `expected refusal for ${JSON.stringify(bad)}`);
    assert.throws(() => manifestFragment(bound, { appRemoveProviders: [bad] }), /removeProviders/);
  }
  assert.deepEqual(
    androidHostMetadata({ removeProviders: sentry }),
    androidHostMetadata({ removeProviders: [...sentry].reverse() }),
  );
  assert.deepEqual(androidHostMetadata({ removeProviders: [] }), {});

  const dir = mkdtempSync(resolve(tmpdir(), 'exact-remove-providers-'));
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'SentryApp',
      app: { id: 'dev.exact.sentry', name: 'SentryApp' },
      host: { android: { removeProviders: sentry } },
    }));
    const manifest = readManifest(dir, 'sentry');
    assert.deepEqual(manifest.host.android.removeProviders, sentry);
    assert.deepEqual(withVendorReach([], manifest).map(r => r.grant), [`Android removed providers (${sentry.join(', ')})`]);

    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
      name: 'SentryApp',
      app: { id: 'dev.exact.sentry', name: 'SentryApp' },
      host: { android: { removeProviders: ['dev.exact.canvas.Files'] } },
    }));
    assert.throws(() => readManifest(dir, 'sentry'), /protected provider/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

need('fixture', built('contract', 'exact-bake'))('Android publication requires bound package manifest permissions even without a module receipt', async () => {
  const { spawnSync } = await import('node:child_process');
  const { generateKeyPairSync, sign } = await import('node:crypto');
  const { chmodSync } = await import('node:fs');
  const { classifyArtifacts } = await import('./app.mjs');
  const { publishStream, streamCandidates } = await import('./publisher.mjs');
  const { canonicalBytes, classify } = await import('./deploy.mjs');
  const { DirectoryOrigin } = await import('./origin.mjs');

  const targetDir = resolve(import.meta.dir, '..', process.env.CARGO_TARGET_DIR || 'target', 'debug');
  const graphTool = resolve(targetDir, `exact-bake${EXE}`);
  const contractBin = resolve(targetDir, `contract${EXE}`);

  const root = mkdtempSync(resolve(tmpdir(), 'exact-android-pub-perms-'));
  const env = { ...process.env, EXACT_UPDATE_TRUST: 'production', EXACT_GAME_PROOF_PROFILE: 'release' };
  const target = 'aarch64-linux-android';
  const network = 'android.permission.ACCESS_NETWORK_STATE';
  const capture = 'android.permission.DETECT_SCREEN_CAPTURE';
  const vibrate = 'android.permission.VIBRATE';
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const rawKey = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
  const key = { id: 'test', public: rawKey };
  const signer = { keyId: 'test', sign: head => ({ keyId: 'test', ed25519: sign(null, canonicalBytes(head), privateKey).toString('base64') }) };

  try {
    const device = resolve(root, 'node_modules/@exact/device');
    mkdirSync(device, { recursive: true });
    writeFileSync(resolve(device, 'package.json'), JSON.stringify({ name: '@exact/device', exports: { '.': './exact.json' } }));
    writeFileSync(resolve(device, 'exact.json'), JSON.stringify({
      kind: 'interface', name: '@exact/device', version: '1.0.0', grants: [],
      shapes: { BatteryManager: { level: 'number' } },
      names: [{ source: 'getBattery', live: true, answers: 'BatteryManager', substitute: { default: { level: 1 } } }],
      views: [], hatches: [],
    }));
    const provider = resolve(root, 'node_modules/@fixture/provider/android');
    mkdirSync(provider, { recursive: true });
    writeFileSync(resolve(provider, '../package.json'), JSON.stringify({ name: '@fixture/provider', exports: { './android': './android/exact.json' } }));
    symlinkSync(resolve(import.meta.dir, '../packages/gamepad'), resolve(root, 'node_modules/@exact/gamepad'), 'dir');
    writeFileSync(resolve(root, 'package.json'), JSON.stringify({ dependencies: { '@exact/device': '1.0.0', '@exact/gamepad': '1.0.0' } }));

    const compiledPlans = new Map();
    const writeApp = ({ permissions = [], contractSource, providerManifest = {} }) => {
      const manifest = {
        app: { id: 'com.example.pubperms', name: 'PubPerms' },
        deploy: { store: { android: 'A' }, signing: { key: 'test', keys: { test: rawKey } } },
        implementations: { '@exact/device': { android: '@fixture/provider/android' } },
        ...(permissions.length ? { host: { android: { permissions } } } : {}),
      };
      writeFileSync(resolve(root, 'app.json'), JSON.stringify(manifest));
      writeFileSync(resolve(root, 'app.contract'), contractSource);
      writeFileSync(resolve(provider, 'exact.json'), JSON.stringify({
        kind: 'implementation', implements: '@exact/device@^1.0', platform: 'android', targets: ['android'],
        sources: { kotlin: ['.'] }, class: 'capture.Module', manifest: providerManifest,
      }));
      const planPath = resolve(root, 'built.plan');
      let plan = compiledPlans.get(contractSource);
      if (!plan) {
        const compiled = spawnSync(contractBin, ['build', resolve(root, 'app.contract'), '-o', planPath], { encoding: 'utf8' });
        assert.equal(compiled.status, 0, compiled.stderr);
        plan = readFileSync(planPath);
        compiledPlans.set(contractSource, plan);
      } else {
        writeFileSync(planPath, plan);
      }
      return { manifest, plan };
    };

    const deviceContract = 'use getBattery, BatteryManager from "@exact/device"\ncomponent App\n  resource battery = getBattery() as shape BatteryManager else empty(level=-1)\n  view\n    text "battery"\n';
    const makeCohort = (installedPermissions, contractSource) => {
      const { plan } = writeApp({ contractSource, providerManifest: {} });
      const compatRun = spawnSync(graphTool, ['compat', root, '--platform', 'android', '--target', target, '--json', '--grants', ''], {
        env: { ...env, EXACT_ANDROID_MANIFEST_PERMISSIONS: JSON.stringify(installedPermissions) }, encoding: 'utf8',
      });
      assert.equal(compatRun.status, 0, compatRun.stderr);
      const compat = JSON.parse(compatRun.stdout);
      const compatFile = resolve(root, 'cohort-compat.json');
      writeFileSync(compatFile, JSON.stringify(compat));
      const planFile = resolve(root, 'cohort.plan');
      writeFileSync(planFile, plan);
      const graphRun = spawnSync(graphTool, ['graph', planFile, compatFile, target, root], { env, encoding: 'utf8' });
      assert.equal(graphRun.status, 0, graphRun.stderr);
      const graph = JSON.parse(graphRun.stdout);
      return { version: 1, compat, binary: 'binary', sources: graph.sources };
    };

    let publishSeq = 0;
    const evaluate = async (cohort, { manifest, plan }, tools) => {
      const app = { id: 'com.example.pubperms', name: 'pubperms', displayName: 'PubPerms', dir: root, target: root, manifest };
      const stream = { channel: 'prod', compatibilityId: cohort.compat.id };
      const origin = new DirectoryOrigin(resolve(root, `origin-${++publishSeq}`));
      const bundle = { plan: { bytes: plan, sha256: '0'.repeat(64), formatVersion: cohort.compat.inputs.formatVersion, kernelSchema: cohort.compat.inputs.kernelSchema }, assets: [] };
      const [update] = await streamCandidates(app, origin, [{ stream, head: { assets: [] }, cohort, platform: 'android' }], env, {
        tools,
        snapshot: { bundle },
      });
      assert.equal(update.reason, undefined, update.reason);
      const check = classifyArtifacts(update.build, cohort, key);
      const keys = resolve(root, `keys-${publishSeq}`);
      const table = await classify({
        app, origin, opts: { keys }, channel: 'prod', snapshot: { dirty: false, changes: [] }, release: `rel-${publishSeq}`,
        bundle: update.bundle, compat: {}, builds: {}, platforms: ['android'], wantOrigin: false,
        knownStreams: [{ stream, head: null, cohort, platform: 'android', build: { compat: cohort.compat, binary: { sha256: cohort.binary } } }],
        candidates: new Map([[stream.compatibilityId, update]]),
      });
      const streamRow = table.rows.find(r => r.kind === 'stream' && r.platform === 'android');
      const tryPublish = () => publishStream({
        origin, row: { ...update.row, receipt: cohort }, bundle: update.bundle, compat: cohort.compat, app, signer,
        release: `pub-${publishSeq}`, snapshot: { commit: '0'.repeat(40), dirty: true }, opts: { keys }, log() {}, build: update.build,
      });
      return { update, check, streamRow, tryPublish };
    };

    // 1. Pure-Contract app (no module receipt): adding ACCESS_NETWORK_STATE only to bound package exact.json refuses publication.
    const withoutNetwork = makeCohort(['android.permission.INTERNET'], deviceContract);
    const withNetwork = makeCohort([network, 'android.permission.INTERNET'], deviceContract);
    const addedNetwork = writeApp({ contractSource: deviceContract, providerManifest: { permissions: [network] } });

    const refusedPure = await evaluate(withoutNetwork, addedNetwork, { graph: graphTool });
    assert.equal(refusedPure.check.bundle, false);
    assert.ok(refusedPure.check.needsBinary.some(m => m.includes(`app.plan: androidPermissions.${network}`)), JSON.stringify(refusedPure.check));
    assert.equal(refusedPure.streamRow.action, 'binary');
    assert.ok(refusedPure.streamRow.reason.includes(network), refusedPure.streamRow.reason);
    await assert.rejects(refusedPure.tryPublish, new RegExp(network));

    const admittedPure = await evaluate(withNetwork, addedNetwork, { graph: graphTool });
    assert.equal(admittedPure.check.bundle, true, JSON.stringify(admittedPure.check));
    assert.equal(admittedPure.streamRow.action, 'bundle');
    assert.equal((await admittedPure.tryPublish()).action, 'published');

    // 2. TypeScript app whose module receipt omits the permission (`androidPermissions: []`) still refuses via app.plan.
    writeFileSync(resolve(root, 'app.ts'), "export const grants = '';\n");
    const tsWithoutNetwork = makeCohort(['android.permission.INTERNET'], deviceContract);
    const tsWithNetwork = makeCohort([network, 'android.permission.INTERNET'], deviceContract);
    const tsAddedNetwork = writeApp({ contractSource: deviceContract, providerManifest: { permissions: [network] } });
    const stubTs = resolve(root, 'stub-ts-bake.mjs');
    writeFileSync(stubTs, `#!/usr/bin/env bun
import { mkdirSync, copyFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
const out = process.argv[process.argv.indexOf('--out') + 1];
mkdirSync(out, { recursive: true });
copyFileSync(${JSON.stringify(resolve(root, 'built.plan'))}, resolve(out, 'app.plan'));
writeFileSync(resolve(out, 'app.hbc'), 'bytecode');
writeFileSync(resolve(out, 'app.module.json'), JSON.stringify({ appId: 'com.example.pubperms', grants: '', typescriptRuntime: 0, androidPermissions: [] }));
`);
    chmodSync(stubTs, 0o755);
    const refusedTs = await evaluate(tsWithoutNetwork, tsAddedNetwork, { graph: graphTool, typescript: stubTs });
    assert.equal(refusedTs.check.bundle, false);
    assert.ok(refusedTs.check.needsBinary.some(m => m.includes(`app.plan: androidPermissions.${network}`)), JSON.stringify(refusedTs.check));
    assert.equal(refusedTs.streamRow.action, 'binary');
    await assert.rejects(refusedTs.tryPublish, new RegExp(network));

    const admittedTs = await evaluate(tsWithNetwork, tsAddedNetwork, { graph: graphTool, typescript: stubTs });
    assert.equal(admittedTs.check.bundle, true, JSON.stringify(admittedTs.check));
    assert.equal(admittedTs.streamRow.action, 'bundle');
    assert.equal((await admittedTs.tryPublish()).action, 'published');
    rmSync(resolve(root, 'app.ts'));

    // 3. Adding DETECT_SCREEN_CAPTURE to app.json host.android.permissions refuses cohorts lacking it and admits cohorts holding it.
    const addedCapture = writeApp({ contractSource: deviceContract, providerManifest: { permissions: [network] }, permissions: [capture] });
    const refusedCapture = await evaluate(withNetwork, addedCapture, { graph: graphTool });
    assert.equal(refusedCapture.check.bundle, false);
    assert.ok(refusedCapture.check.needsBinary.some(m => m.includes(`app.plan: androidPermissions.${capture}`)), JSON.stringify(refusedCapture.check));
    const withBoth = makeCohort([network, capture, 'android.permission.INTERNET'], deviceContract);
    const admittedCapture = await evaluate(withBoth, addedCapture, { graph: graphTool });
    assert.equal(admittedCapture.check.bundle, true, JSON.stringify(admittedCapture.check));

    // 4. Pure-Contract app calling a name-derived permission (`playEffect` -> VIBRATE) refuses cohorts lacking VIBRATE.
    const gamepadRead = 'use getGamepads, GamepadList from "@exact/gamepad"\ncomponent App\n  resource pads = getGamepads() as shape GamepadList else empty(available=false, gamepads=[], current=none)\n  view\n    text "pads"\n';
    const gamepadVibrate = 'use getGamepads, playEffect, GamepadList, GamepadHapticsResult from "@exact/gamepad"\ncomponent App\n  resource pads = getGamepads() as shape GamepadList else empty(available=false, gamepads=[], current=none)\n  mutation rumble as shape GamepadHapticsResult\n  action buzz\n    send rumble = playEffect(index=0, type="dual-rumble", duration=100)\n  view\n    button press=buzz\n      text "buzz"\n';
    const withoutVibrate = makeCohort(['android.permission.INTERNET'], gamepadRead);
    const withVibrate = makeCohort(['android.permission.INTERNET', vibrate], gamepadRead);
    const builtVibrate = writeApp({ contractSource: gamepadVibrate });
    const refusedVibrate = await evaluate(withoutVibrate, builtVibrate, { graph: graphTool });
    assert.equal(refusedVibrate.check.bundle, false);
    assert.ok(refusedVibrate.check.needsBinary.some(m => m.includes(`app.plan: androidPermissions.${vibrate}`)), JSON.stringify(refusedVibrate.check));
    const admittedVibrate = await evaluate(withVibrate, builtVibrate, { graph: graphTool });
    assert.equal(admittedVibrate.check.bundle, true, JSON.stringify(admittedVibrate.check));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}, 30_000);

test('WeChat query and explicit-component SDK callbacks follow LLP 1133.030 D9 allow-list', async () => {
  const { manifestFragment, androidHostProblems, androidHostMetadata, callbackProblems } = await import('./android-manifest.mjs');

  // 1. com.tencent.mm query is admitted in both host.android.queries and package manifest.queries; unlisted packages remain refused.
  const appQueryXml = manifestFragment([], { appQueries: [{ package: 'com.tencent.mm' }] });
  assert.ok(appQueryXml.includes('<package android:name="com.tencent.mm" />'));
  const pkgQueryXml = manifestFragment([{
    extension: 'wechat', className: 'com.example.wechat.WeChatModule',
    manifest: { queries: [{ package: 'com.tencent.mm' }] },
  }]);
  assert.ok(pkgQueryXml.includes('<package android:name="com.tencent.mm" />'));
  assert.throws(() => manifestFragment([], { appQueries: [{ package: 'com.example.unlisted' }] }), /not on the list/);

  // 2. Direct concrete class at <applicationId>.wxapi.WXEntryActivity emits a single exported <activity> with fixed attributes.
  const directXml = manifestFragment([], {
    appQueries: [{ package: 'com.tencent.mm' }],
    appCallbacks: [{ role: 'wechat-entry', class: 'com.example.app.wxapi.WXEntryActivity' }],
    applicationId: 'com.example.app',
  });
  assert.ok(directXml.includes('<activity android:name="${applicationId}.wxapi.WXEntryActivity" android:exported="true" android:launchMode="singleTask" android:taskAffinity="${applicationId}" android:theme="@style/ExactTranslucent" android:excludeFromRecents="true" android:allowTaskReparenting="false" tools:node="replace" />'), directXml);
  assert.ok(!directXml.includes('<activity-alias'), directXml);
  assert.ok(!directXml.includes('exact.privacy_policy'), directXml);

  // 3. Variant / different-package app class emits an unexported target <activity> plus an exported ${applicationId}-prefixed <activity-alias>.
  const variantXml = manifestFragment([], {
    appCallbacks: [{ role: 'wechat-entry', class: 'com.example.app.wxapi.WXEntryActivity' }],
    applicationId: 'com.example.app.dev',
  });
  assert.ok(variantXml.includes('<activity android:name="com.example.app.wxapi.WXEntryActivity" android:exported="false" android:launchMode="singleTask" android:taskAffinity="${applicationId}" android:theme="@style/ExactTranslucent" android:excludeFromRecents="true" android:allowTaskReparenting="false" tools:node="replace" />'), variantXml);
  assert.ok(variantXml.includes('<activity-alias android:name="${applicationId}.wxapi.WXEntryActivity" android:targetActivity="com.example.app.wxapi.WXEntryActivity" android:exported="true" tools:node="replace" />'), variantXml);

  // 4. Bound package callback emits target in package namespace + ${applicationId} alias (both entry and pay roles).
  const pkgXml = manifestFragment([{
    extension: 'wechat', className: 'com.acme.wechat.WeChatModule',
    manifest: {
      queries: [{ package: 'com.tencent.mm' }],
      callbacks: [
        { role: 'wechat-entry', class: 'com.acme.wechat.WeChatEntryActivity' },
        { role: 'wechat-pay', class: 'com.acme.wechat.WeChatPayEntryActivity' },
      ],
    },
  }], { applicationId: 'com.example.app' });
  assert.ok(pkgXml.includes('<activity android:name="com.acme.wechat.WeChatEntryActivity" android:exported="false"'), pkgXml);
  assert.ok(pkgXml.includes('<activity-alias android:name="${applicationId}.wxapi.WXEntryActivity" android:targetActivity="com.acme.wechat.WeChatEntryActivity" android:exported="true" tools:node="replace" />'), pkgXml);
  assert.ok(pkgXml.includes('<activity-alias android:name="${applicationId}.wxapi.WXPayEntryActivity" android:targetActivity="com.acme.wechat.WeChatPayEntryActivity" android:exported="true" tools:node="replace" />'), pkgXml);

  // 5. Refusals: unknown role, extra/inherited keys, duplicate roles, namespace violations, reserved app classes, collisions.
  assert.throws(() => manifestFragment([], { appCallbacks: [{ role: 'qq-entry', class: 'com.example.QqEntry' }] }), /not on the list/);
  assert.throws(() => manifestFragment([], { appCallbacks: [{ role: 'wechat-entry', class: 'com.example.Entry', exported: true }] }), /"exported"/);
  assert.throws(() => manifestFragment([], { appCallbacks: [{ role: 'wechat-entry', class: 'com.example.Entry', taskAffinity: 'other' }] }), /"taskAffinity"/);
  assert.throws(() => manifestFragment([], { appCallbacks: [{ role: 'wechat-entry', class: 'dev.exact.app.Entry' }] }), /reserved class/);
  assert.throws(() => manifestFragment([], { appCallbacks: [{ role: 'wechat-entry', class: 'androidx.core.Entry' }] }), /reserved class/);
  assert.throws(() => manifestFragment([], { appCallbacks: 'bad' }), /not a list/);
  const inherited = Object.assign(Object.create({ role: 'wechat-entry' }), { class: 'com.example.Entry' });
  assert.ok(callbackProblems([inherited]).some(p => p.includes('not on the list')));
  // Duplicate role across app and package or within one list.
  assert.throws(() => manifestFragment([{
    extension: 'wechat', className: 'com.acme.wechat.Module',
    manifest: { callbacks: [{ role: 'wechat-entry', class: 'com.acme.wechat.Entry' }] },
  }], { appCallbacks: [{ role: 'wechat-entry', class: 'com.example.app.Entry' }], applicationId: 'com.example.app' }), /already claimed/);
  assert.throws(() => manifestFragment([], {
    appCallbacks: [
      { role: 'wechat-entry', class: 'com.example.A' },
      { role: 'wechat-entry', class: 'com.example.B' },
    ],
  }), /twice/);
  // Package class outside its own Kotlin package is refused (including subpackage and prefix lookalike).
  for (const badClass of ['com.example.app.wxapi.WXEntryActivity', 'com.acme.wechat.sub.Entry', 'com.acme.wechat2.Entry']) {
    assert.throws(() => manifestFragment([{
      extension: 'wechat', className: 'com.acme.wechat.Module',
      manifest: { callbacks: [{ role: 'wechat-entry', class: badClass }] },
    }], { applicationId: 'com.example.app' }), /not a class in com\.acme\.wechat/);
  }
  // Collision with a package-private activity of the same name is refused.
  assert.throws(() => manifestFragment([{
    extension: 'wechat', className: 'com.acme.wechat.Module',
    manifest: {
      activities: [{ name: 'com.acme.wechat.Entry', private: true }],
      callbacks: [{ role: 'wechat-entry', class: 'com.acme.wechat.Entry' }],
    },
  }], { applicationId: 'com.example.app' }), /twice/);

  // 6. androidHostProblems & androidHostMetadata validate and canonicalize callbacks.
  assert.equal(androidHostProblems({ callbacks: [{ role: 'wechat-entry', class: 'com.example.app.WeChatEntry' }] }).length, 0);
  assert.ok(androidHostProblems({ callbacks: [{ role: 'unknown', class: 'com.example.app.Entry' }] }).length > 0);
  assert.deepEqual(
    androidHostMetadata({ callbacks: [{ role: 'wechat-pay', class: 'com.example.Pay' }, { role: 'wechat-entry', class: 'com.example.Entry' }] }),
    androidHostMetadata({ callbacks: [{ role: 'wechat-entry', class: 'com.example.Entry' }, { role: 'wechat-pay', class: 'com.example.Pay' }] }),
  );
  assert.deepEqual(androidHostMetadata({ callbacks: [] }), {});
});
