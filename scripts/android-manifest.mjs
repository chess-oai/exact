// An Android implementation's manifest fragment (LLP 1133.030 D9, D12 item 4; LLP 1133.026 D19 item 3;
// LLP 1133.012 D12 item 3): the components and queries a package declares in its `exact.json` `"manifest"`, checked
// against an allow-list and written into the APK's generated manifest. Every package gets this seam (LLP 1133.001
// D8), so the list bounds what any package runs with no session and which packages and services it can see: what it
// names, and nothing the XML could say besides, is all a fragment can add. A package that needs another action or
// type amends the list in its RFC.
//
//   "manifest": {
//     "receivers": [{"name": "<class>", "directBootAware": true, "actions": ["android.intent.action.BOOT_COMPLETED"]}],
//     "services": [{"name": "<class>", "directBootAware": true, "foregroundServiceType": "systemExempted"}],
//     "queries": [{"package": "com.google.android.apps.healthdata"}, {"action": "android.intent.action.TTS_SERVICE"},
//                 {"action": "android.intent.action.SENDTO", "scheme": "mailto"}],
//     "activities": [{"name": "<class>", "actions": ["androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE"]},
//                    {"name": "<class>", "private": true, "theme": "translucent"}],
//     "aliases": [{"name": "<class>", "targetActivity": "<an activity above>", "action": "android.intent.action.VIEW_PERMISSION_USAGE",
//                  "category": "android.intent.category.HEALTH_PERMISSIONS"}],
//     "carAppService": {"name": "<class>", "category": "POI", "minCarApiLevel": 1},
//     "permissions": ["android.permission.ACCESS_NETWORK_STATE"],
//     "metadata": [{"name": "com.google.android.gms.wallet.api.enabled", "value": "true"},
//                  {"name": "com.google.firebase.messaging.default_notification_icon", "resource": "@drawable/exact_notification"}]
//   }
//
// Receivers and services are `exported="false"`, but for a service another app binds: the system's protected broadcasts still reach an unexported receiver,
// and a receiver for the package's own alarm needs no action, since its intent is explicit. An activity is either:
// (a) exported for an action on `ACTIVITY_ACTIONS`, using `Theme.NoDisplay` to open the app's privacy policy carried in
// `exact.privacy_policy` meta-data (Health Connect's rationale, [Health Connect: get started](https://developer.android.com/health-and-fitness/guides/health-connect/develop/get-started)); or
// (b) package-private (`"private": true`), emitted with `android:exported="false"`, no intent filter, a theme on
// `PRIVATE_ACTIVITY_THEMES` (default `"translucent"` -> `@style/ExactTranslucent`, or `"opaque"` -> `@style/ExactLaunch`),
// and `tools:node="replace"` so an explicit-intent trampoline (for example a `ComponentActivity` hosting a third-party
// sheet) stays internal to the package.
// A service bound by another app through a permission only that app holds (`SERVICE_BINDS`: Google Pay's callbacks,
// LLP 1133.034 D5) is exported, since the binder is Play services' process; the permission is what guards it.
// A service a library's own exported receiver starts (`LIBRARY_SERVICES`: Firebase's messaging) is unexported and
// answers that library's action, and the library's `<provider>`, which would run at every process start, is removed.
// An alias is guarded by `START_VIEW_PERMISSION_USAGE`, which only the system holds. A permission is only one whose
// protection level is `normal`, on `NORMAL_PERMISSIONS` (LLP 1133.031 D12 item 1), which the system grants at install
// and asks nothing for. Runtime permissions require a grant line, and some also require use of a module name
// (LLP 1133.002 D6, LLP 1133.008 D6, LLP 1133.008.000 D5).
// There is no `<provider>` but a library's removed one, and no `android:process`.

import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { grantBeside } from './grant-advice.mjs';
import { implementationFor, moduleInterfaces } from '../js/bake/src/typescript.mjs';
import { EXACT_PATHS, androidAuthCallbacks, rawAndroidWebCredentials } from './links.mjs';
import { mavenRepositoryProblems, normalizeMavenRepositories } from './android-maven.mjs';

/** The broadcasts a package's receiver may name: the boot, the package replaced, the clock and zone, the exact-alarm
 * switch (LLP 1133.030 D9). */
export const RECEIVER_ACTIONS = new Set([
  'android.intent.action.BOOT_COMPLETED',
  'android.intent.action.LOCKED_BOOT_COMPLETED',
  'android.intent.action.TIME_SET',
  'android.intent.action.TIMEZONE_CHANGED',
  'android.intent.action.MY_PACKAGE_REPLACED',
  'android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED',
]);

/** The foreground service types a package's service may declare. */
export const SERVICE_TYPES = new Set(['systemExempted']);

/** Translation's registrar eagerly migrates model files when ML Kit's provider initializes the process. */
const defersMlKit = bound => bound.some(b => b.maven?.some(c => c.startsWith('com.google.mlkit:translate:')));

/** Kotlin factories for the bound packages. When translation defers ML Kit, all SDK clients share its initializer. */
export function extensionFactories(bound) {
  const deferred = defersMlKit(bound);
  return bound.map(pkg => {
    const usesMlKit = deferred && pkg.maven?.some(c => c.startsWith('com.google.mlkit:') || c.startsWith('com.google.android.gms:play-services-mlkit-'));
    const guard = pkg.className === 'exact.translation.TranslationModule' ? 'if (!c.agent) ' : '';
    const init = usesMlKit ? `${guard}ExactMlKit.initialize(c.application); ` : '';
    const make = `{ c -> ${init}${pkg.className}(c) }`;
    const factory = pkg.reader ? `dev.exact.canvas.SynchronousExtension(${pkg.className}::read) ${make}` : make;
    return `        ${JSON.stringify(pkg.extension)} to ${factory},`;
  });
}

/** Firebase libraries added to `@exact/calls` under `device.calls-push` when `@exact/push` is absent (LLP 1133.033 D12). */
export const CALLS_PUSH_MAVEN = [
  'com.google.firebase:firebase-messaging:26.0.1',
  'com.google.android.gms:play-services-base:18.9.0',
];

/** Augment `@exact/calls` when `device.calls-push` is active: adds `android-push/` Kotlin sources,
 * `dev.exact.calls_push=true` meta-data, and—when `@exact/push` is not bound—standalone `CallsPushService` + FCM libs. */
export function withCallsPush(bound, callsPush) {
  if (!callsPush) return bound;
  const hasPush = bound.some(b => b.extension === 'push');
  return bound.map(b => {
    if (b.extension !== 'calls') return b;
    const pushDir = b.dirs?.[0] ? resolve(b.dirs[0], '../android-push') : null;
    const dirs = pushDir && existsSync(pushDir) && !b.dirs.includes(pushDir) ? [...b.dirs, pushDir] : (b.dirs ?? []);
    const maven = hasPush ? b.maven : [...new Set([...(b.maven ?? []), ...CALLS_PUSH_MAVEN])];
    const base = b.manifest ?? {};
    const metadata = [...(base.metadata ?? []), { name: 'dev.exact.calls_push', value: 'true' },
      ...(hasPush ? [] : [{ name: 'firebase_messaging_auto_init_enabled', value: 'false' },
        { name: 'firebase_messaging_installation_id_enabled', value: 'false' }])];
    const services = hasPush ? base.services
      : [...(base.services ?? []), { name: 'exact.calls.CallsPushService', actions: ['com.google.firebase.MESSAGING_EVENT'] }];
    return { ...b, dirs, maven, callsPush: true, manifest: { ...base, ...(services ? { services } : {}), metadata } };
  });
}

/** Optional `ExtensionRoster` overrides for host-side `@exact/calls` cold push and FCM token lookup. */
export const callsRosterOverrides = bound => {
  const calls = bound.find(b => b.extension === 'calls');
  if (!calls) return [];
  return [
    '    override val callsCarrier: dev.exact.canvas.CallsPushCarrier = exact.calls.CallsCarrier',
    ...(calls.callsPush ? ['    override val callsPushToken: dev.exact.canvas.CallsPushTokenProvider = exact.calls.CallsFcm'] : []),
  ];
};

/** Emitted beside the roster of an APK that defers ML Kit. Google's manual initializer runs once per process. */
export const mlKitInitializer = bound => defersMlKit(bound) ? ['', `object ExactMlKit {
    private var initialized = false

    @Synchronized fun initialize(context: android.content.Context) {
        if (initialized) return
        com.google.mlkit.common.MlKit.initialize(context)
        initialized = true
    }
}`] : [];

/** The packages a fragment may make visible (`<queries>`): Health Connect's provider on Android 13 and earlier (LLP
 * 1133.026 D19 item 3) and WeChat for mainland-China Open SDK login (LLP 1133.030 D9, #2828). */
export const QUERY_PACKAGES = new Set(['com.google.android.apps.healthdata', 'com.tencent.mm']);

/** The service intent actions a fragment may make visible (`<queries>`): speech recognition and synthesis on apps
 * targeting API 30 and later (LLP 1133.012 D12 item 3). */
export const QUERY_ACTIONS = new Set(['android.speech.RecognitionService', 'android.intent.action.TTS_SERVICE']);

/** The activity intents, by action and data scheme, a fragment may make visible: the mail and message composers'
 * (LLP 1133.024 D22 item 6), whether one resolves being `composeStatus`. */
export const QUERY_SCHEMES = { 'android.intent.action.SENDTO': new Set(['mailto', 'smsto']) };

/** The services another app binds: each binder's permission, and the actions its intent may name (LLP 1133.034 D5). */
export const SERVICE_BINDS = new Map([
  ['com.google.android.gms.permission.BIND_PAYMENTS_CALLBACK_SERVICE', new Set(['com.google.android.gms.wallet.callback.PAYMENT_DATA_CALLBACKS'])],
]);

/** The services a library starts from its own receiver in the app's process, by the one action each answers, with the
 * library's providers the build removes from the merged manifest (`tools:node="remove"`). Firebase's messaging client
 * starts its `FirebaseMessagingService` from `FirebaseInstanceIdReceiver`, and its `FirebaseInitProvider` would
 * initialize Firebase before `Application.onCreate` at every process start; the package initializes it at first use
 * instead (LLP 1133.004.000 D6). */
export const LIBRARY_SERVICES = new Map([['com.google.firebase.MESSAGING_EVENT', ['com.google.firebase.provider.FirebaseInitProvider']]]);

/** The `<meta-data>` a package may declare, by name, with its one value or resource (LLP 1133.034 D13: Google Pay's
 * switch; Firebase's messaging client off at launch and using registration tokens for Expo's push service, and
 * the channel and small icon it gives a notification message shown while the app is in the background, which are the
 * app's default channel and its `exact_notification` drawable, `android-channels.mjs`'). */
export const METADATA = new Map([
  ['com.google.android.gms.wallet.api.enabled', { value: 'true' }],
  ['dev.exact.calls_push', { value: 'true' }],
  ['firebase_messaging_auto_init_enabled', { value: 'false' }],
  ['firebase_messaging_installation_id_enabled', { value: 'false' }],
  ['com.google.firebase.messaging.default_notification_channel_id', { value: 'default' }],
  ['com.google.firebase.messaging.default_notification_icon', { resource: '@drawable/exact_notification' }],
]);

/** The actions an exported rationale activity may answer: Health Connect's request to show the app's privacy policy. */
export const ACTIVITY_ACTIONS = new Set(['androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE']);

/** The themes a package-private activity (`private: true`) may name (LLP 1133.030 D9). */
export const PRIVATE_ACTIVITY_THEMES = new Map([
  ['translucent', '@style/ExactTranslucent'],
  ['opaque', '@style/ExactLaunch'],
]);

/** Closed allow-list of SDK-mandated explicit-component callback roles (LLP 1133.030 D9, #2828).
 * Each role maps to the `${applicationId}`-prefixed component name the external app starts. */
export const CALLBACK_ROLES = new Map([
  ['wechat-entry', 'wxapi.WXEntryActivity'],
  ['wechat-pay', 'wxapi.WXPayEntryActivity'],
]);

const CALLBACK_FIELDS = new Set(['role', 'class']);
const RESERVED_APP_CALLBACK_PREFIXES = /^(?:dev\.exact|android|androidx)\./;

/** Validate `host.android.callbacks` or a bound package's `manifest.callbacks` (LLP 1133.030 D9). */
export function callbackProblems(list, { owner = null, ownPackage = null } = {}) {
  const label = owner ? `${owner}: its manifest fragment callbacks` : 'app.json host.android.callbacks';
  const suffix = ' (LLP 1133.030 D9\'s allow-list)';
  if (!Array.isArray(list)) return [`${label} is not a list${suffix}`];
  const problems = [], roles = new Set(), allowed = [...CALLBACK_ROLES.keys()].join(', ');
  for (const c of list) {
    if (c == null || typeof c !== 'object' || Array.isArray(c)) { problems.push(`${label} gives a callback that is not an object${suffix}`); continue; }
    let badKey = false;
    for (const key of Object.keys(c)) {
      if (!CALLBACK_FIELDS.has(key)) { problems.push(`${label} gives a callback "${key}", which the list does not allow${suffix}`); badKey = true; }
    }
    if (badKey) continue;
    const role = Object.hasOwn(c, 'role') ? c.role : undefined;
    const cls = Object.hasOwn(c, 'class') ? c.class : undefined;
    if (typeof role !== 'string' || !CALLBACK_ROLES.has(role)) {
      problems.push(`${label} gives callback role ${JSON.stringify(role)}, which is not on the list (${allowed})${suffix}`);
      continue;
    }
    if (roles.has(role)) { problems.push(`${label} declares callback role ${JSON.stringify(role)} twice${suffix}`); continue; }
    roles.add(role);
    if (typeof cls !== 'string' || !/^[A-Za-z_]\w*(\.[A-Za-z_]\w*)+$/.test(cls)) {
      problems.push(`${label} gives ${role} an invalid class name ${JSON.stringify(cls)}${suffix}`);
      continue;
    }
    if (ownPackage !== null) {
      if (!ownPackage || cls.slice(0, cls.lastIndexOf('.')) !== ownPackage) {
        problems.push(`${label} names ${JSON.stringify(cls)}, not a class in ${ownPackage}${suffix}`);
      }
    } else if (RESERVED_APP_CALLBACK_PREFIXES.test(cls)) {
      problems.push(`${label} names reserved class ${JSON.stringify(cls)}; app callbacks must live outside dev.exact.*, android.*, and androidx.*${suffix}`);
    }
  }
  return problems;
}

/** An alias's action and category: Android 14's permission-usage entry for Health (LLP 1133.026 D19 item 3). */
export const ALIAS_ACTIONS = new Set(['android.intent.action.VIEW_PERMISSION_USAGE']);
export const ALIAS_CATEGORIES = new Set(['android.intent.category.HEALTH_PERMISSIONS']);

/** Install-time permissions an app or package can declare (LLP 1133.030 D9, LLP 1133.031 D12). */
export const NORMAL_PERMISSIONS = new Set([
  'android.permission.ACCESS_NETWORK_STATE',
  'android.permission.DETECT_SCREEN_CAPTURE',
  'android.permission.FOREGROUND_SERVICE',
  'android.permission.FOREGROUND_SERVICE_DATA_SYNC',
  'android.permission.MODIFY_AUDIO_SETTINGS',
  'android.permission.RUN_USER_INITIATED_JOBS',
]);

// Only the package providing the POI service may declare its map permission.
const MAP_TEMPLATES = 'androidx.car.app.MAP_TEMPLATES';

/** The one POI service in this APK. Its owning package also owns the optional map permission. */
export function carAppService(bound) {
  let service;
  for (const { extension, className, manifest } of bound) {
    if (manifest?.carAppService === undefined) continue;
    const row = manifest.carAppService;
    const refuse = (why) => { throw new Error(`${extension}'s Android carAppService: ${why}`); };
    if (Array.isArray(row) && row.length > 1) refuse(`a second car service ${JSON.stringify(row[1]?.name)} is not allowed`);
    if (!row || typeof row !== 'object' || Array.isArray(row)) refuse('expected one service object');
    if (service) refuse(`a second car service ${JSON.stringify(row.name)} conflicts with ${service.name}`);
    for (const key of Object.keys(row)) if (!['name', 'category', 'minCarApiLevel'].includes(key)) refuse(`${key}=${JSON.stringify(row[key])} is not allowed`);
    const own = className.slice(0, className.lastIndexOf('.'));
    if (!own || typeof row.name !== 'string' || !/^[A-Za-z_]\w*(\.[A-Za-z_]\w*)+$/.test(row.name) || row.name.slice(0, row.name.lastIndexOf('.')) !== own) refuse(`${JSON.stringify(row.name)} must name a class in ${own}`);
    if (row.category !== 'POI') refuse(`category ${JSON.stringify(row.category)} must be POI`);
    if (!Number.isInteger(row.minCarApiLevel) || row.minCarApiLevel < 1 || row.minCarApiLevel > 8) refuse(`minCarApiLevel ${JSON.stringify(row.minCarApiLevel)} must be an integer from 1 to 8`);
    service = row;
  }
  return service;
}

/** Prefer the narrowest grant that directly declares the permission. A package's
 * name-derived permission also needs the call that derives it (e.g. getUserMedia). */
function androidPermissionGrant(permission, appDir) {
  let table;
  try { table = readFileSync(new URL('../runner/src/device.rs', import.meta.url), 'utf8').replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\//g, ''); }
  catch { return; } // A partial checkout can still name the offending permission and the allow-list.
  const hints = [];
  for (const [, row] of table.matchAll(/^    Device \{([\s\S]*?)^    \},/gm)) {
    const name = /\bname:\s*"([^"]+)"/.exec(row)?.[1];
    if (!name) continue;
    for (const [, writes, field] of row.matchAll(/\bandroid(_writes)?:\s*(&\[[^\]]*\]|\w+)/g)) {
      const array = field.startsWith('&[') ? field : new RegExp(`\\bconst ${field}\\s*:[^=]+?=\\s*(&\\[[^\\]]*\\])`).exec(table)?.[1];
      const names = [...(array ?? '').matchAll(/"([^" ]+)(?: maxSdkVersion=\d+)?"/g)].map(m => m[1]);
      if (names.includes(permission)) hints.push({ grant: `device.${name}`, writes: !!writes, count: names.length });
    }
  }
  hints.sort((a, b) => Number(a.writes) - Number(b.writes) || a.count - b.count || a.grant.localeCompare(b.grant));
  const lines = grant => grantBeside(grant, table);
  if (hints.length) return `Use ${lines(hints[0].grant)}${hints[0].writes ? ' with a package call that writes under this grant' : ''}.`;

  // The app can install an interface outside Exact. Resolve it as the builder
  // does, then consider standard packages the author could add to this app.
  const advice = new Set();
  for (const root of new Set([appDir, resolve(import.meta.dir, '..')].filter(Boolean))) {
    let interfaces;
    try { interfaces = moduleInterfaces(root); } catch { continue; }
    for (const iface of interfaces) {
      const spec = iface.declaration;
      let impl;
      try { impl = implementationFor(root, iface, 'android')?.json; } catch { /* an unrelated package can lack a binding */ }
      const addNames = (declaration, inheritedGrants) => {
        if (!Array.isArray(declaration?.names)) return;
        for (const name of declaration.names) {
          if (Array.isArray(name?.targets) && !name.targets.includes('android')) continue;
          for (const [key, value] of Object.entries(name?.derives?.android ?? {})) {
            if (value !== permission && !(value && typeof value === 'object' && Object.values(value).includes(permission))) continue;
            const grants = Array.isArray(name.grants) ? name.grants : inheritedGrants;
            const grant = key.startsWith('device.') ? key : Array.isArray(grants) && grants[0];
            const call = name.source ?? name.send ?? name.event;
            if (typeof call === 'string' && typeof grant === 'string' && /^[a-z][a-z0-9.-]*$/.test(grant)) {
              const option = Array.isArray(name.derives.android) || key.startsWith('device.') ? '' : typeof value === 'string' ? ` using ${key}` :
                ` using ${key}=${JSON.stringify(Object.keys(value).find(k => value[k] === permission))}`;
              advice.add(`${lines(grant)} with ${call} from ${iface.name}${option}`);
            }
          }
        }
      };
      addNames(spec, spec.grants);
      addNames(impl, impl?.grants ?? spec.grants);
    }
    if (advice.size) return `Use ${[...advice].sort().join(' or ')}.`;
  }
}

/** The Android backup rule domains (`<exclude domain="…" path="…" />`, LLP 1133.010 D6). */
export const BACKUP_DOMAINS = new Set(['root', 'file', 'database', 'sharedpref', 'external']);
const FQCN = /^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)+$/;
const BUILTIN_BACKUP_EXCLUDE = { domain: 'file', path: 'exact-presence/' };
const PROTECTED_PROVIDERS = new Set(['androidx.startup.InitializationProvider']);

/** Validate `backupExclude` entries (LLP 1133.010 D6): allowed Android backup domains and safe relative paths. */
export function backupExcludeProblems(list, source = 'app.json host.android.backupExclude') {
  if (!Array.isArray(list)) return [`${source}: expected an array of { domain, path } entries`];
  const allowed = [...BACKUP_DOMAINS].join(', ');
  const problems = [];
  for (const entry of list) {
    if (entry == null || typeof entry !== 'object' || Array.isArray(entry)) {
      problems.push(`${source}: expected an object with domain and path`);
      continue;
    }
    const keys = Object.keys(entry).sort().join();
    if (keys !== 'domain,path' || !Object.hasOwn(entry, 'domain') || !Object.hasOwn(entry, 'path')) {
      problems.push(`${source}: each entry must have only domain and path`);
      continue;
    }
    if (typeof entry.domain !== 'string' || !BACKUP_DOMAINS.has(entry.domain)) {
      problems.push(`${source}: domain ${JSON.stringify(entry.domain)} must be one of ${allowed}`);
    }
    if (typeof entry.path !== 'string' || !entry.path.length || entry.path.startsWith('/') || entry.path.includes('\\')
      || entry.path.split('/').includes('..') || /[\x00-\x1f\x7f<>&"']/.test(entry.path)) {
      problems.push(`${source}: path ${JSON.stringify(entry.path)} must be a non-empty relative path without leading "/", "..", "\\" or XML/control characters`);
    }
  }
  return problems;
}

/** Deduplicated backup exclusions from the app and bound packages, sorted deterministically (exact-presence/ stays built in). */
export function fragmentBackupExcludes(bound, appExcludes = []) {
  const problems = backupExcludeProblems(appExcludes);
  if (problems.length) throw new Error(problems.join('\n'));
  const seen = new Map();
  const add = (list) => {
    for (const { domain, path } of list) {
      if (domain === BUILTIN_BACKUP_EXCLUDE.domain && path === BUILTIN_BACKUP_EXCLUDE.path) continue;
      seen.set(`${domain}\0${path}`, { domain, path });
    }
  };
  add(appExcludes);
  for (const { extension, manifest } of bound) {
    if (manifest?.backupExclude == null) continue;
    const ps = backupExcludeProblems(manifest.backupExclude, `${extension}'s Android implementation: its manifest fragment backupExclude`);
    if (ps.length) throw new Error(ps.join('\n'));
    add(manifest.backupExclude);
  }
  return [...seen.values()].sort((a, b) => a.domain.localeCompare(b.domain) || a.path.localeCompare(b.path));
}

/** Exact's backup XML files (`exact_backup.xml` and `exact_data_extraction.xml`), always keeping `file/exact-presence/` first. */
export function backupRulesXml(excludes = []) {
  const entries = [BUILTIN_BACKUP_EXCLUDE, ...excludes.filter(e => !(e.domain === BUILTIN_BACKUP_EXCLUDE.domain && e.path === BUILTIN_BACKUP_EXCLUDE.path))];
  const lines = (indent) => entries.map(({ domain, path }) => `${indent}<exclude domain="${domain}" path="${path}" />`).join('\n');
  return {
    backup: `<?xml version="1.0" encoding="utf-8"?>\n<full-backup-content>\n${lines('    ')}\n</full-backup-content>\n`,
    extraction: `<?xml version="1.0" encoding="utf-8"?>\n<data-extraction-rules>\n    <cloud-backup>\n${lines('        ')}\n    </cloud-backup>\n    <device-transfer>\n${lines('        ')}\n    </device-transfer>\n</data-extraction-rules>\n`,
  };
}

/** Write generated backup XML overrides when exclusions are declared and return `-PbackupResDir=…` (or `[]` when using `:canvas` defaults). */
export function backupExcludeArgs(bound, appExcludes, appBuildDir) {
  const resDir = resolve(appBuildDir, 'backup/res');
  rmSync(resDir, { recursive: true, force: true });
  const excludes = fragmentBackupExcludes(bound, appExcludes ?? []);
  if (!excludes.length) return [];
  const { backup, extraction } = backupRulesXml(excludes);
  mkdirSync(resolve(resDir, 'xml'), { recursive: true });
  writeFileSync(resolve(resDir, 'xml/exact_backup.xml'), backup);
  writeFileSync(resolve(resDir, 'xml/exact_data_extraction.xml'), extraction);
  return [`-PbackupResDir=${resDir}`];
}

/** Validate strictly subtractive ContentProvider removals (LLP 1133.030 D9): third-party AAR providers only. */
export function removeProviderProblems(list, bound = [], source = 'app.json host.android.removeProviders') {
  if (!Array.isArray(list)) return [`${source}: expected an array of fully-qualified ContentProvider class names`];
  const ownPackages = new Set(bound.map(b => typeof b?.className === 'string' ? b.className.slice(0, b.className.lastIndexOf('.')) : '').filter(Boolean));
  const problems = [];
  for (const name of new Set(list)) {
    if (typeof name !== 'string' || !FQCN.test(name)) {
      problems.push(`${source}: ${JSON.stringify(name)} must be a fully-qualified class name`);
      continue;
    }
    const pkg = name.slice(0, name.lastIndexOf('.'));
    if (name.startsWith('dev.exact.') || name.startsWith('android.') || PROTECTED_PROVIDERS.has(name) || ownPackages.has(pkg)) {
      problems.push(`${source}: ${name} is a protected provider and cannot be removed`);
    }
  }
  return problems;
}

/** Validate `host.android` declarations checked outside JSON schema (permissions, backup exclusions, removed providers, callbacks, mavenRepositories). */
export function androidHostProblems(android, appDir) {
  if (!android || typeof android !== 'object') return [];
  return [
    ...(Array.isArray(android.permissions) ? permissionProblems(android.permissions, appDir) : []),
    ...(Array.isArray(android.backupExclude) ? backupExcludeProblems(android.backupExclude) : []),
    ...(Array.isArray(android.removeProviders) ? removeProviderProblems(android.removeProviders) : []),
    ...(Array.isArray(android.callbacks) ? callbackProblems(android.callbacks) : []),
    ...(android.mavenRepositories !== undefined ? mavenRepositoryProblems(android.mavenRepositories) : []),
  ];
}

/** Native source comparisons use the app's declarations. The installed names come from Gradle's merge. */
export function androidHostMetadata({ permissions = [], backupExclude = [], removeProviders = [], callbacks = [], mavenRepositories = [], webCredentials = [], ...host } = {}) {
  const excludes = [...new Map(backupExclude.filter(e => !(e?.domain === BUILTIN_BACKUP_EXCLUDE.domain && e?.path === BUILTIN_BACKUP_EXCLUDE.path))
    .map(e => [`${e.domain}\0${e.path}`, { domain: e.domain, path: e.path }])).values()]
    .sort((a, b) => a.domain.localeCompare(b.domain) || a.path.localeCompare(b.path));
  const sortedCallbacks = [...callbacks]
    .filter(c => c && typeof c.role === 'string' && typeof c.class === 'string')
    .map(c => ({ role: c.role, class: c.class }))
    .sort((a, b) => a.role.localeCompare(b.role) || a.class.localeCompare(b.class));
  const repos = normalizeMavenRepositories(mavenRepositories);
  const credentials = rawAndroidWebCredentials({ host: { android: { webCredentials } } }).map(c => c.host);
  return {
    ...host,
    ...(permissions.length ? { permissions: [...new Set(permissions)].sort() } : {}),
    ...(excludes.length ? { backupExclude: excludes } : {}),
    ...(removeProviders.length ? { removeProviders: [...new Set(removeProviders)].sort() } : {}),
    ...(sortedCallbacks.length ? { callbacks: sortedCallbacks } : {}),
    ...(repos.length ? { mavenRepositories: repos } : {}),
    ...(credentials.length ? { webCredentials: credentials } : {}),
  };
}

/** The app reports every invalid declaration. A package keeps its manifest-fragment diagnostic. */
export function permissionProblems(list, appDir, extension, ownsCar = false) {
  const owner = extension === undefined ? null : `${extension}'s Android implementation`;
  const fragment = what => `${owner}: its manifest fragment ${what} (LLP 1133.031 D12 item 1: normal permissions only; a runtime permission comes from a grant line)`;
  const source = 'app.json host.android.permissions';
  if (!Array.isArray(list)) return [owner ? fragment('has permissions that are not a list') : `${source}: expected an array of permission names`];
  const allowed = [...NORMAL_PERMISSIONS].join(', ');
  const problems = [];
  for (const name of new Set(list)) {
    if (NORMAL_PERMISSIONS.has(name) || (ownsCar && name === MAP_TEMPLATES)) continue;
    if (owner) return [name === MAP_TEMPLATES ? `${owner} asks for ${name} without its own carAppService (LLP 1133.030 D9)` :
      fragment(`asks for ${JSON.stringify(name)}, which is not on the list`)];
    if (name === MAP_TEMPLATES) {
      problems.push(`${source} asks for ${name} without its own carAppService. Only the package declaring that service may request it. Normal permissions: ${allowed}`);
      continue;
    }
    const hint = typeof name === 'string' && androidPermissionGrant(name, appDir);
    problems.push(`${source}: ${JSON.stringify(name)} is not on the allow-list (normal permissions only): ${allowed}. Runtime permissions come from a grant line.${hint ? ' ' + hint : ''}`);
  }
  return problems;
}

/** Permissions from the app and its bound packages, merged with grant-derived names by the APK builder. */
export function fragmentPermissions(bound, appPermissions = [], appDir) {
  const car = carAppService(bound);
  const problems = permissionProblems(appPermissions, appDir);
  if (problems.length) throw new Error(problems.join('\n'));
  const names = new Set(appPermissions);
  for (const { extension, manifest } of bound) {
    if (manifest?.permissions == null) continue;
    const [problem] = permissionProblems(manifest.permissions, appDir, extension, !!car && manifest.carAppService === car);
    if (problem) throw new Error(problem);
    for (const name of manifest.permissions) names.add(name);
  }
  return [...names];
}

const FIELDS = {
  receivers: new Set(['name', 'directBootAware', 'actions']),
  services: new Set(['name', 'directBootAware', 'foregroundServiceType', 'permission', 'actions']),
  queries: new Set(['package', 'action', 'scheme']),
  activities: new Set(['name', 'actions', 'private', 'theme']),
  aliases: new Set(['name', 'targetActivity', 'action', 'category']),
  metadata: new Set(['name', 'value', 'resource']),
};

const ONE = { receivers: 'receiver', services: 'service', queries: 'query', activities: 'activity', aliases: 'alias', metadata: 'meta-data' };

const escape = (s) => s.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');

/** The `<meta-data>` names a package's configuration key may fill (LLP 1133.021 §9 item 7), for a vendor SDK that reads
 * its key from the manifest by its own name: Google's Maps SDK, `com.google.android.geo.API_KEY` ([set
 * up](https://developers.google.com/maps/documentation/android-sdk/config)). An interface opts a key in with
 * `"metadata": "<name>"` in its `config.android` declaration. */
export const CONFIG_METADATA = new Set(['com.google.android.geo.API_KEY']);

/** The `<meta-data>` lines `configs` (`packageConfigs`' entries) fill. Throws, naming the package, for a name not on
 * [CONFIG_METADATA] and for a name two packages fill. */
export function configMetaData(configs) {
  const lines = [], filled = new Map();
  for (const { name, declared, values } of configs) for (const [key, d] of Object.entries(declared)) {
    if (d.metadata === undefined) continue;
    if (!CONFIG_METADATA.has(d.metadata)) throw new Error(`${name}'s exact.json: its android configuration key ${key} fills <meta-data> ${JSON.stringify(d.metadata)}, which is not on the list (scripts/android-manifest.mjs CONFIG_METADATA)`);
    if (filled.has(d.metadata)) throw new Error(`${name} and ${filled.get(d.metadata)} both fill <meta-data> ${d.metadata}; an app binds one of them`);
    filled.set(d.metadata, name);
    if (values[key] !== undefined) lines.push(`        <meta-data android:name="${d.metadata}" android:value="${escape(String(values[key]))}" />`);
  }
  return lines;
}

/** `fragment` (from [manifestFragment]) with `meta` lines inside its `<application>`, made if it has none. */
export function withMetaData(fragment, meta) {
  if (!meta.length) return fragment;
  if (fragment.includes('    <application>\n')) return fragment.replace('    <application>\n', () => `    <application>\n${meta.join('\n')}\n`);
  return [fragment, '    <application>', ...meta, '    </application>'].filter(Boolean).join('\n');
}

function addQueries(queries, list, refuse) {
  if (!Array.isArray(list)) refuse('has queries that is not a list');
  for (const c of list) {
    for (const key of Object.keys(c ?? {})) if (!FIELDS.queries.has(key)) refuse(`gives a query "${key}", which the list does not allow`);
    const keys = Object.keys(c ?? {}).sort().join();
    if (c == null || typeof c !== 'object' || Array.isArray(c) || !['package', 'action', 'action,scheme'].includes(keys)) refuse('gives a query without exactly one of package or action (with a scheme or not)');
    if (Object.hasOwn(c, 'package')) {
      if (!QUERY_PACKAGES.has(c.package)) refuse(`gives a query the package ${JSON.stringify(c.package)}, which is not on the list`);
      queries.add(`        <package android:name="${c.package}" />`);
    } else if (Object.hasOwn(c, 'scheme')) {
      if (typeof c.action !== 'string' || !Object.hasOwn(QUERY_SCHEMES, c.action) || !QUERY_SCHEMES[c.action].has(c.scheme)) refuse(`gives a query the action ${JSON.stringify(c.action)} with the scheme ${JSON.stringify(c.scheme)}, which is not on the list`);
      queries.add(`        <intent><action android:name="${c.action}" /><data android:scheme="${c.scheme}" /></intent>`);
    } else {
      if (!QUERY_ACTIONS.has(c.action)) refuse(`gives a query the action ${JSON.stringify(c.action)}, which is not on the list`);
      queries.add(`        <intent><action android:name="${c.action}" /></intent>`);
    }
  }
}

/** Merge the app's and bound implementations' visibility queries with the packages' application entries.
 * A refused entry names its source. A rationale activity carries the app's privacy policy as meta-data. */
export function manifestFragment(bound, { privacyPolicy = null, appQueries = [], appRemoveProviders = [], appCallbacks = [], applicationId = null } = {}) {
  const lines = [], queries = new Set(), names = new Set(), removed = new Set(), claimedRoles = new Map();
  let hasWorkManagerService = false;
  if (defersMlKit(bound)) removed.add('com.google.mlkit.common.internal.MlKitInitProvider');
  addQueries(queries, appQueries, (what) => { throw new Error(`app.json host.android.queries: ${what} (LLP 1133.030 D9's allow-list)`); });
  const appRemoved = removeProviderProblems(appRemoveProviders, bound);
  if (appRemoved.length) throw new Error(appRemoved.join('\n'));
  for (const p of appRemoveProviders) removed.add(p);
  const addCallbacks = (list, owner, ownPackage) => {
    const ps = callbackProblems(list, { owner, ownPackage });
    if (ps.length) throw new Error(ps.join('\n'));
    const label = owner ? `${owner}: its manifest fragment callbacks` : 'app.json host.android.callbacks';
    for (const c of list) {
      if (claimedRoles.has(c.role)) throw new Error(`${label} claims callback role ${JSON.stringify(c.role)}, already claimed by ${claimedRoles.get(c.role)} (LLP 1133.030 D9's allow-list)`);
      claimedRoles.set(c.role, owner ?? 'app.json host.android.callbacks');
      const suffix = CALLBACK_ROLES.get(c.role);
      const callbackPlaceholder = `\${applicationId}.${suffix}`;
      const resolvedCallback = applicationId ? `${applicationId}.${suffix}` : callbackPlaceholder;
      const direct = !!applicationId && c.class === resolvedCallback;
      if (names.has(c.class)) throw new Error(`${label} declares ${c.class} twice (LLP 1133.030 D9's allow-list)`);
      names.add(c.class);
      if (!direct) {
        if (names.has(resolvedCallback)) throw new Error(`${label} declares ${resolvedCallback} twice (LLP 1133.030 D9's allow-list)`);
        names.add(resolvedCallback);
        lines.push(
          `        <activity android:name="${c.class}" android:exported="false" android:launchMode="singleTask" android:taskAffinity="\${applicationId}" android:theme="@style/ExactTranslucent" android:excludeFromRecents="true" android:allowTaskReparenting="false" tools:node="replace" />`,
          `        <activity-alias android:name="${callbackPlaceholder}" android:targetActivity="${c.class}" android:exported="true" tools:node="replace" />`,
        );
      } else {
        lines.push(
          `        <activity android:name="${callbackPlaceholder}" android:exported="true" android:launchMode="singleTask" android:taskAffinity="\${applicationId}" android:theme="@style/ExactTranslucent" android:excludeFromRecents="true" android:allowTaskReparenting="false" tools:node="replace" />`,
        );
      }
    }
  };
  if (appCallbacks != null && (!Array.isArray(appCallbacks) || appCallbacks.length)) addCallbacks(appCallbacks, null, null);
  const car = carAppService(bound);
  if (car) {
    names.add(car.name);
    // The POI row admits a template service. The library also ships unrelated connection,
    // permission and notification components in its own manifest.
    queries.add('        <provider android:authorities="androidx.car.app.connection" android:name="androidx.car.app.connection.provider" tools:node="remove" />');
    lines.push('        <activity android:name="androidx.car.app.CarAppPermissionActivity" tools:node="remove" />',
      '        <receiver android:name="androidx.car.app.notification.CarAppNotificationBroadcastReceiver" tools:node="remove" />',
      `        <service android:name="${car.name}" android:exported="true" tools:node="replace">`, '            <intent-filter>',
      '                <action android:name="androidx.car.app.CarAppService" />', '                <category android:name="androidx.car.app.category.POI" />',
      '            </intent-filter>', '        </service>',
      '        <meta-data android:name="com.google.android.gms.car.application" android:resource="@xml/automotive_app_desc" tools:node="replace" />',
      `        <meta-data android:name="androidx.car.app.minCarApiLevel" android:value="${car.minCarApiLevel}" tools:node="replace" />`);
  }
  let rationaleActivities = 0;
  for (const impl of bound) {
    const fragment = impl.manifest;
    if (fragment == null) continue;
    const who = `${impl.extension}'s Android implementation`, refuse = (what) => { throw new Error(`${who}: its manifest fragment ${what} (LLP 1133.030 D9's allow-list)`); };
    if (typeof fragment !== 'object' || Array.isArray(fragment)) refuse('is not an object');
    // A component is the package's own class: one in the exact Java/Kotlin package of its `class`.
    const own = impl.className.split('.').slice(0, -1).join('.'), rationaleTargets = new Set();
    const component = (kind, c) => {
      if (typeof c.name !== 'string' || !own || !/^[A-Za-z_]\w*(\.[A-Za-z_]\w*)+$/.test(c.name) || c.name.slice(0, c.name.lastIndexOf('.')) !== own) refuse(`names ${JSON.stringify(c.name)}, not a class in ${own}`);
      if (names.has(c.name)) refuse(`declares ${c.name} twice`);
      names.add(c.name);
    };
    const listed = (set, value, what) => { if (!set.has(value)) refuse(`gives ${what} ${JSON.stringify(value)}, which is not on the list`); };
    // Aliases name an activity, so activities come first whatever the object's order.
    const kinds = Object.keys(fragment).sort((a, b) => (a === 'aliases') - (b === 'aliases'));
    for (const kind of kinds) {
      const list = fragment[kind];
      if (kind === 'queries') { addQueries(queries, list, refuse); continue; }
      if (kind === 'carAppService' || kind === 'permissions' || kind === 'backupExclude') continue;
      if (kind === 'removeProviders') {
        const ps = removeProviderProblems(list, bound, `${who}: its manifest fragment removeProviders`);
        if (ps.length) throw new Error(ps.join('\n'));
        for (const p of list) removed.add(p);
        continue;
      }
      if (kind === 'callbacks') { addCallbacks(list, who, own); continue; }
      if (!Object.hasOwn(FIELDS, kind)) refuse(`names "${kind}"; only ${[...Object.keys(FIELDS), 'carAppService', 'permissions', 'backupExclude', 'removeProviders', 'callbacks'].join(', ')} are allowed`);
      if (!Array.isArray(list)) refuse(`has ${kind} that is not a list`);
      for (const c of list) {
        for (const key of Object.keys(c ?? {})) if (!FIELDS[kind].has(key)) refuse(`gives a ${ONE[kind]} "${key}", which the list does not allow`);
        if (kind === 'metadata') {
          const field = Object.hasOwn(c ?? {}, 'resource') ? 'resource' : 'value';
          if (c == null || typeof c !== 'object' || Array.isArray(c) || typeof c.name !== 'string' || typeof c[field] !== 'string' || (field === 'resource' && Object.hasOwn(c, 'value'))) refuse('gives a meta-data without a string name and one string value or resource');
          if (!METADATA.has(c.name) || METADATA.get(c.name)[field] !== c[field]) refuse(`gives the meta-data ${JSON.stringify(c.name)} the ${field} ${JSON.stringify(c[field])}, which is not on the list`);
          if (names.has(c.name)) refuse(`declares ${c.name} twice`);
          names.add(c.name);
          lines.push(`        <meta-data android:name="${escape(c.name)}" android:${field}="${escape(c[field])}" />`);
          continue;
        }
        if (c == null || typeof c !== 'object' || Array.isArray(c)) refuse(`gives a ${ONE[kind]} that is not an object`);
        if (kind === 'services' && c.name === 'androidx.work.impl.foreground.SystemForegroundService') {
          if (c.foregroundServiceType !== 'dataSync' || c.directBootAware !== undefined || c.permission !== undefined || c.actions !== undefined) refuse('gives WorkManager a service declaration other than dataSync');
          if (names.has(c.name) && !hasWorkManagerService) refuse(`declares ${c.name} twice`);
          if (!hasWorkManagerService) {
            lines.push(`        <service android:name="${c.name}" android:exported="false" android:foregroundServiceType="dataSync" tools:node="merge" />`);
            hasWorkManagerService = true;
            names.add(c.name);
          }
          continue;
        }
        component(kind, c);
        if (kind === 'services' && c.permission === 'android.permission.BIND_JOB_SERVICE') {
          if (c.foregroundServiceType !== undefined || c.directBootAware !== undefined || c.actions !== undefined) refuse('gives a BIND_JOB_SERVICE service a foreground type, direct boot or actions');
          lines.push(`        <service android:name="${c.name}" android:exported="false" android:permission="android.permission.BIND_JOB_SERVICE" />`);
          continue;
        }
        if (kind === 'activities') {
          if (Object.hasOwn(c, 'private') && c.private !== undefined) {
            if (c.private !== true) refuse(`gives ${c.name} private=${JSON.stringify(c.private)}; omit private for a rationale activity or set private: true`);
            if (Object.hasOwn(c, 'actions') && c.actions !== undefined) refuse(`gives private activity ${c.name} actions; a private activity is unexported and takes no intent filter`);
            const hasTheme = Object.hasOwn(c, 'theme') && c.theme !== undefined;
            const themeName = hasTheme ? c.theme : 'translucent';
            if (typeof themeName !== 'string' || !PRIVATE_ACTIVITY_THEMES.has(themeName)) refuse(`gives private activity ${c.name} the theme ${JSON.stringify(c.theme)}, which is not on the list`);
            const theme = PRIVATE_ACTIVITY_THEMES.get(themeName);
            lines.push(`        <activity android:name="${c.name}" android:exported="false" android:theme="${theme}" tools:node="replace" />`);
            continue;
          }
          if (Object.hasOwn(c, 'theme') && c.theme !== undefined) refuse(`gives rationale activity ${c.name} a theme; only a private activity names a theme`);
          const actions = Object.hasOwn(c, 'actions') ? (c.actions ?? []) : [];
          if (!Array.isArray(actions) || !actions.length) refuse(`gives ${c.name} no actions; an activity is only for one the system starts or a private activity (private: true)`);
          for (const a of actions) listed(ACTIVITY_ACTIONS, a, `${c.name} the action`);
          rationaleTargets.add(c.name);
          rationaleActivities++;
          lines.push(`        <activity android:name="${c.name}" android:exported="true" android:theme="@android:style/Theme.NoDisplay">`, '            <intent-filter>',
            ...actions.map((a) => `                <action android:name="${a}" />`), '            </intent-filter>', '        </activity>');
          continue;
        }
        if (kind === 'aliases') {
          if (!rationaleTargets.has(c.targetActivity)) refuse(`gives ${c.name} the target ${JSON.stringify(c.targetActivity)}, not an activity it declares`);
          listed(ALIAS_ACTIONS, c.action, `${c.name} the action`);
          listed(ALIAS_CATEGORIES, c.category, `${c.name} the category`);
          lines.push(`        <activity-alias android:name="${c.name}" android:exported="true" android:targetActivity="${c.targetActivity}" android:permission="android.permission.START_VIEW_PERMISSION_USAGE">`,
            '            <intent-filter>', `                <action android:name="${c.action}" />`, `                <category android:name="${c.category}" />`, '            </intent-filter>', '        </activity-alias>');
          continue;
        }
        if (c.directBootAware !== undefined && typeof c.directBootAware !== 'boolean') refuse(`gives ${c.name} a directBootAware that is not true or false`);
        const boot = c.directBootAware ? ' android:directBootAware="true"' : '';
        if (kind === 'receivers') {
          const actions = c.actions ?? [];
          if (!Array.isArray(actions)) refuse(`gives ${c.name} actions that are not a list`);
          for (const a of actions) listed(RECEIVER_ACTIONS, a, `${c.name} the action`);
          if (!actions.length) lines.push(`        <receiver android:name="${c.name}" android:exported="false"${boot} />`);
          else lines.push(`        <receiver android:name="${c.name}" android:exported="false"${boot}>`, '            <intent-filter>',
            ...actions.map((a) => `                <action android:name="${a}" />`), '            </intent-filter>', '        </receiver>');
        } else {
          const type = c.foregroundServiceType;
          if (type !== undefined) listed(SERVICE_TYPES, type, `${c.name} the foreground service type`);
          if (c.permission === undefined && c.actions === undefined) {
            lines.push(`        <service android:name="${c.name}" android:exported="false"${boot}${type ? ` android:foregroundServiceType="${type}"` : ''} />`);
            continue;
          }
          if (c.permission === undefined) {
            if (!Array.isArray(c.actions) || c.actions.length !== 1 || !LIBRARY_SERVICES.has(c.actions[0])) refuse(`gives ${c.name} actions without a permission that are not one library's action on the list`);
            if (type !== undefined || c.directBootAware) refuse(`gives the library's service ${c.name} a foreground type or direct boot`);
            for (const provider of LIBRARY_SERVICES.get(c.actions[0])) removed.add(provider);
            lines.push(`        <service android:name="${c.name}" android:exported="false">`, '            <intent-filter>',
              `                <action android:name="${c.actions[0]}" />`, '            </intent-filter>', '        </service>');
            continue;
          }
          const actions = SERVICE_BINDS.get(c.permission);
          if (!actions) refuse(`gives ${c.name} the permission ${JSON.stringify(c.permission)}, which is not on the list`);
          if (!Array.isArray(c.actions) || !c.actions.length || c.actions.some((a) => !actions.has(a))) refuse(`gives ${c.name} actions that ${c.permission} does not bind`);
          if (type !== undefined || c.directBootAware) refuse(`gives the bound service ${c.name} a foreground type or direct boot`);
          lines.push(`        <service android:name="${c.name}" android:exported="true" android:permission="${c.permission}">`, '            <intent-filter>',
            ...c.actions.map((a) => `                <action android:name="${a}" />`), '            </intent-filter>', '        </service>');
        }
      }
    }
  }
  for (const provider of [...removed].sort()) lines.push(`        <provider android:name="${provider}" tools:node="remove" />`);
  if (rationaleActivities && privacyPolicy) lines.unshift(`        <meta-data android:name="exact.privacy_policy" android:value="${escape(privacyPolicy)}" />`);
  return [
    ...(queries.size ? ['    <queries>', ...queries, '    </queries>'] : []),
    ...(lines.length ? ['    <application>', ...lines, '    </application>'] : []),
  ].join('\n');
}

/** The app's activity as a fragment extends it: `singleTask`, so a link or a share another app sends brings this task
 * forward to `onNewIntent` rather than stacking a second reader in the sender's task. */
const MAIN_ACTIVITY = '        <activity android:name="dev.exact.app.MainActivity" android:launchMode="singleTask" tools:replace="android:launchMode">';

/** `fragment` with `lines` (intent filters) on the app's activity and `meta` on the application: a share target, auth
 * callbacks and links extend one activity element instead of duplicating it. */
function onMainActivity(fragment, lines, meta = []) {
  if (fragment.includes(MAIN_ACTIVITY)) return withMetaData(fragment.replace(MAIN_ACTIVITY, () => [MAIN_ACTIVITY, ...lines].join('\n')), meta);
  return withMetaData(fragment, [...meta, MAIN_ACTIVITY, ...lines, '        </activity>']);
}

/** A browsable VIEW filter for `scheme`: links in other apps and browsers that use it start this activity. */
const viewFilter = (scheme) => [
  '            <intent-filter>',
  '                <action android:name="android.intent.action.VIEW" />',
  '                <category android:name="android.intent.category.DEFAULT" />',
  '                <category android:name="android.intent.category.BROWSABLE" />',
  `                <data android:scheme="${escape(scheme)}" />`,
  '            </intent-filter>',
];

/** The handlers an Android build registers (LLP 1038 D8): each custom scheme of `protocol_handlers`, lowercased, as
 * Android matches schemes case-sensitively; a `distribution_only` one only in a production build, as an Apple archive;
 * never `http` and `https`, which make a browser (Android is not one, docs/reference.md). */
export const androidProtocolHandlers = (manifest, distributed = false) => (manifest?.protocol_handlers ?? [])
  .filter((h) => !['http', 'https'].includes(h.protocol.toLowerCase()) && (!h.distribution_only || distributed))
  .map(({ protocol, url }) => ({ protocol: protocol.toLowerCase(), url }));

/** Both declarations register browsable VIEW filters. Only protocol handlers supply templates to the reader.
 * A URL with no template reaches `location_of` directly (LLP 1038 D8). */
export function withProtocolHandlers(fragment, manifest, distributed = false) {
  const handlers = androidProtocolHandlers(manifest, distributed), urlSchemes = manifest?.host?.android?.urlSchemes ?? [];
  const schemes = new Set([...handlers.map((h) => h.protocol), ...urlSchemes.flatMap((s) => [s, s.toLowerCase()])]);
  if (!schemes.size) return fragment;
  const metadata = handlers.length ? [`        <meta-data android:name="dev.exact.protocol_handlers" android:value="${escape(JSON.stringify(handlers))}" />`] : [];
  return onMainActivity(fragment, [...schemes].flatMap(viewFilter), metadata);
}

/** Digital Asset Links `asset_statements` string resource for `host.android.webCredentials`, linking the APK back to
 * each host's `/.well-known/assetlinks.json` for Google Password Manager credential sharing. */
export function assetStatementsXml(hosts) {
  const json = JSON.stringify(hosts.map(({ origin }) => ({ include: `${origin}/.well-known/assetlinks.json` })));
  // Android's string resource parser treats unescaped quotes and apostrophes as syntax characters.
  const value = escape(json.replaceAll('\\', '\\\\')).replaceAll('&quot;', '\\"').replaceAll("'", "\\'");
  return `<?xml version="1.0" encoding="utf-8"?>\n<resources>\n    <string name="exact_asset_statements" translatable="false">${value}</string>\n</resources>\n`;
}

/** Write generated `asset_statements` string resources when `host.android.webCredentials` is declared and return
 * `-PassetStatementsResDir=…` (or `[]` when absent). */
export function assetStatementsArgs(manifest, appBuildDir) {
  const resDir = resolve(appBuildDir, 'asset-statements/res');
  rmSync(resDir, { recursive: true, force: true });
  const hosts = rawAndroidWebCredentials(manifest);
  if (!hosts.length) return [];
  mkdirSync(resolve(resDir, 'values'), { recursive: true });
  writeFileSync(resolve(resDir, 'values/exact_asset_statements.xml'), assetStatementsXml(hosts));
  return [`-PassetStatementsResDir=${resDir}`];
}

/** Attach `<meta-data android:name="asset_statements" android:resource="@string/exact_asset_statements" />` when
 * `host.android.webCredentials` declares web credential hosts. */
export function withAssetStatements(fragment, hosts = []) {
  if (!hosts.length) return fragment;
  return withMetaData(fragment, ['        <meta-data android:name="asset_statements" android:resource="@string/exact_asset_statements" />']);
}

/** The App Links on the app's activity (LLP 1038 D8): for each claimed host (`androidLinkFilters`), an `autoVerify`
 * https filter, which Android opens in the app once the host's `/.well-known/assetlinks.json` names it, the link's path
 * its location. From Android 15 (API 35) `<uri-relative-filter-group android:allow="false">` leaves each excluded
 * path to the browser; earlier releases ignore the element (Android, "<uri-relative-filter-group>"). The groups are
 * ordered, the first that matches deciding, and a filter with groups matches only a URI a group allows (an emulator on
 * Android 17 opens nothing without it), so a group allowing the scope comes last. The filter's own `pathPrefix`, where
 * `androidLinkFilters` gives one, narrows it on every release. */
export function withAppLinks(fragment, filters = []) {
  if (!filters.length) return fragment;
  const group = (allow, data) => [`                <uri-relative-filter-group${allow ? '' : ' android:allow="false"'}>`, `                    <data ${data} />`, '                </uri-relative-filter-group>'];
  const pathData = (p, exact) => !exact.has(p) && p.endsWith(EXACT_PATHS) ? `android:pathPrefix="${escape(p)}"` : `android:path="${escape(p)}"`;
  // Android's XML resource parser unescapes backslashes before PatternMatcher reads the pattern (Android, "<data>").
  const patternAttr = (p) => `android:pathAdvancedPattern="${escape(p.replaceAll('\\', '\\\\'))}"`;
  const lines = filters.flatMap(({ host, pathPrefix, pathPrefixes = [], paths = [], pathAdvancedPatterns = [], exclude, excludeExact = [], allow, allowPrefixes = [], allowPaths = [], allowAdvancedPatterns = [] }) => {
    const exact = new Set(excludeExact);
    const outer = [
      ...(pathPrefix ? [`                <data android:pathPrefix="${escape(pathPrefix)}" />`] : []),
      ...pathPrefixes.map((p) => `                <data android:pathPrefix="${escape(p)}" />`),
      ...paths.map((p) => `                <data android:path="${escape(p)}" />`),
      ...pathAdvancedPatterns.map((p) => `                <data ${patternAttr(p)} />`),
    ];
    const groups = exclude.length ? [
      ...exclude.flatMap((p) => group(false, pathData(p, exact))),
      ...(allow ? group(true, `android:pathPrefix="${escape(allow)}"`) : []),
      ...allowPrefixes.flatMap((p) => group(true, `android:pathPrefix="${escape(p)}"`)),
      ...allowPaths.flatMap((p) => group(true, `android:path="${escape(p)}"`)),
      ...allowAdvancedPatterns.flatMap((p) => group(true, patternAttr(p))),
    ] : [];
    return [
      '            <intent-filter android:autoVerify="true">',
      '                <action android:name="android.intent.action.VIEW" />',
      '                <category android:name="android.intent.category.DEFAULT" />',
      '                <category android:name="android.intent.category.BROWSABLE" />',
      '                <data android:scheme="https" />',
      `                <data android:host="${escape(host)}" />`,
      ...outer,
      ...groups,
      '            </intent-filter>',
    ];
  });
  return onMainActivity(fragment, lines);
}

/** HTTPS auth callbacks have their own exact-path App Link for browsers without Auth Tab. Custom schemes share
 * their protocol handler's filter. The runner checks the full endpoint and state; HTTP loopback is not registered. */
export function withAuthCallbacks(fragment, callbacks = [], manifest = null) {
  const endpoints = androidAuthCallbacks(callbacks, manifest);
  const schemes = [...new Set(endpoints.filter(callback => new URL(callback).protocol !== 'https:').map(callback => new URL(callback).protocol.slice(0, -1)))];
  if (!endpoints.length) return fragment;
  // A scheme a protocol handler already filters is not filtered twice.
  const filters = schemes.filter((scheme) => !fragment.includes(viewFilter(scheme).join('\n'))).flatMap(viewFilter);
  for (const callback of endpoints.filter(callback => new URL(callback).protocol === 'https:')) {
    const url = new URL(callback);
    filters.push('            <intent-filter android:autoVerify="true">',
      '                <action android:name="android.intent.action.VIEW" />',
      '                <category android:name="android.intent.category.DEFAULT" />',
      '                <category android:name="android.intent.category.BROWSABLE" />',
      `                <data android:scheme="https" android:host="${escape(url.hostname)}" android:path="${escape(decodeURIComponent(url.pathname))}" />`,
      '            </intent-filter>');
  }
  // A hostless scheme:/path cannot be narrowed by android:path: Android ignores paths without a host.
  const app = onMainActivity(fragment, filters, [`        <meta-data android:name="dev.exact.auth.callbacks" android:value="${escape(JSON.stringify(endpoints))}" />`]);
  const queries = [
    '        <intent><action android:name="android.support.customtabs.action.CustomTabsService" /></intent>',
    '        <intent><action android:name="android.intent.action.VIEW" /><category android:name="android.intent.category.BROWSABLE" /><data android:scheme="https" /></intent>',
  ].join('\n');
  if (app.includes('    </queries>')) return app.replace('    </queries>', () => `${queries}\n    </queries>`);
  return `${app}\n    <queries>\n${queries}\n    </queries>`;
}

/** Leave an explicit Gradle property to Gradle. Otherwise select the graph from the sources it compiles. */
export function composeArgs(uses, appDir, bound, env) {
  if (uses.includes('dates')) return ['-Pcompose=1'];
  if (['0', '1'].includes(env.ORG_GRADLE_PROJECT_compose)) return [];
  const modules = env.ORG_GRADLE_PROJECT_modulesDir ?? resolve(appDir, 'modules/android');
  const kotlin = new Bun.Glob('**/*.kt');
  for (const dir of [resolve(import.meta.dir, '../host/android/app', modules), ...bound.flatMap(b => b.dirs)]) {
    if (!existsSync(dir)) continue;
    for (const path of kotlin.scanSync({ cwd: dir, absolute: true, dot: true, followSymlinks: true })) {
      const source = readFileSync(path, 'utf8').replace(/\/\*[\s\S]*?\*\//g, ' ');
      if (/\bimport\s+androidx\s*\.\s*compose\s*\.|@Composable\b/.test(source)) return ['-Pcompose=1'];
    }
  }
  return [];
}

export const systemWidgets = manifest => (manifest.widgets ?? []).filter(row => row.families?.some(f => f.startsWith('system')));

/** The modules selected for the APK also select the classpaths its lock report resolves. An unlocked development
 * APK includes the player so a live edit can add video. A locked app links it only when its plan uses it. */
export function androidLibraryArgs(app, bound, uses, env, liveVideo = false) {
  return [...composeArgs(uses, app.dir, bound, env), ...(uses.includes('video') || liveVideo ? ['-Pvideo=1'] : []),
    ...(uses.includes('videoPictureInPicture') || liveVideo ? ['-PvideoPictureInPicture=1'] : []),
    ...(systemWidgets(app.manifest).length ? ['-Pwidgets=1'] : []), `-PcarAppService=${carAppService(bound)?.name ?? ''}`];
}

/** A changed manifest needs a new bake. Once it matches, every ABI must agree before Gradle signs the package. */
export function assembleWithManifestPermissions(gradle, task, {names, mergedPermissions, bakes, analysis}) {
  const manifest = ':app:writeReleaseManifestPermissions';
  if (!gradle([manifest])) return false;
  if (mergedPermissions() !== names || analysis) return undefined;
  for (const {compat} of bakes) {
    if (JSON.stringify(compat.inputs.androidLinked?.permissions) !== names) {
      throw new Error(`Android permissions for ${compat.target} differ from the merged manifest; rebuild before signing`);
    }
  }
  if (!gradle([manifest, task])) return false;
  if (mergedPermissions() !== names) throw new Error('Android manifest permissions changed during packaging; rebuild the APK');
  return true;
}
