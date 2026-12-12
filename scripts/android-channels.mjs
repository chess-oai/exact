// An Android app's notification resources (LLP 1133.004.000 D1, D3, D6), written under `res` for the Gradle shell:
// the channels the bake resolved (`reach.androidChannels`, `bake/src/channels.rs`) as a list the host reads
// (`xml/exact_channels.xml`, `Channels.kt`), their names and descriptions as string resources per strings table,
// their sounds in `res/raw`, the status bar's small icon from the manifest's `monochrome` icon, and Firebase's
// options from `google-services.json` for an app that pushes.
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, extname, resolve } from 'node:path';
import { androidImplementations } from '../js/bake/src/typescript.mjs';
import { pickIcon, placeRgba, readPng, resize } from './app-icons.mjs';
import { encodePng } from './png.mjs';

/** The small icon's densities: 24 dp at each, as Material sizes a status bar icon. */
const DENSITIES = { mdpi: 24, hdpi: 36, xhdpi: 48, xxhdpi: 72, xxxhdpi: 96 };

/** The resource directory a strings table's BCP 47 tag goes to: the base table is the default (`values`), a bare
 * language its own (`values-es`), and anything more Android's BCP 47 form (`values-b+pt+BR`). */
export function valuesDirectory(tag, base) {
  if (tag === base) return 'values';
  return /^[a-z]{2,3}$/.test(tag) ? `values-${tag}` : `values-b+${tag.split('-').join('+')}`;
}

/** A string resource's text: XML's escapes, then the resource compiler's own (a backslash, quotes, `@` or `?`
 * leading). */
export const resourceText = (v) => v.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('\\', '\\\\')
  .replaceAll("'", "\\'").replaceAll('"', '\\"').replace(/^([@?])/, '\\$1');

/** The small icon (D3): the `monochrome` glyph, its transparent margin trimmed, fitted into Material's 22 dp live
 * area of a 24 dp square at each density. Null when the manifest has none. */
export function notificationIcon(manifest, dir) {
  const glyph = pickIcon(manifest, dir, { formats: ['png'], native: false, purposes: ['monochrome'], px: 96, glyph: true, name: "Android's notification icon" });
  if (!glyph) return null;
  const image = readPng(glyph.path);
  let [left, top, right, bottom] = [image.width, image.height, -1, -1];
  for (let y = 0; y < image.height; y++) for (let x = 0; x < image.width; x++) {
    if (image.data[(y * image.width + x) * 4 + 3] === 0) continue;
    left = Math.min(left, x); right = Math.max(right, x); top = Math.min(top, y); bottom = Math.max(bottom, y);
  }
  if (right < 0) return null;
  const [w, h] = [right - left + 1, bottom - top + 1], trimmed = { width: w, height: h, data: new Uint8Array(w * h * 4) };
  for (let y = 0; y < h; y++) trimmed.data.set(image.data.subarray(((top + y) * image.width + left) * 4, ((top + y) * image.width + left + w) * 4), y * w * 4);
  return Object.fromEntries(Object.entries(DENSITIES).map(([density, px]) => {
    // Shrunk only: a glyph smaller than the live area keeps its size.
    const live = (px * 22) / 24, scale = Math.min(live / w, live / h, 1);
    const [sw, sh] = [Math.max(1, Math.round(w * scale)), Math.max(1, Math.round(h * scale))];
    // The glyph's alpha drawn white: Android draws a small icon by its alpha alone.
    const placed = placeRgba(px, px, resize(trimmed, sw, sh), Math.round((px - sw) / 2), Math.round((px - sh) / 2));
    for (let i = 0; i < placed.data.length; i += 4) placed.data.fill(255, i, i + 3);
    return [density, placed];
  }));
}

function readGoogleServices(dir, id, path) {
  const files = [];
  for (const file of new Set([path, 'google-services.json'].filter((f) => typeof f === 'string'))) {
    const full = resolve(dir, file);
    files.push(full);
    let json;
    try { json = JSON.parse(readFileSync(full, 'utf8')); } catch { continue; }
    const client = (Array.isArray(json?.client) ? json.client : []).find((c) => c?.client_info?.android_client_info?.package_name === id);
    if (typeof client?.client_info?.mobilesdk_app_id !== 'string') continue;
    const project = json.project_info ?? {};
    const values = Object.fromEntries(Object.entries({ google_app_id: client.client_info.mobilesdk_app_id, gcm_defaultSenderId: project.project_number,
      google_api_key: client.api_key?.[0]?.current_key, project_id: project.project_id, google_storage_bucket: project.storage_bucket })
      .filter(([, v]) => typeof v === 'string' && v));
    return { values, files };
  }
  return { values: null, files };
}

/** Firebase's options for the client in `google-services.json` whose `package_name` is `id` (D6), as the string
 * resources the Google Services Gradle plugin would write, name to text
 * ([the plugin's processing](https://developers.google.com/android/guides/google-services-plugin)), read without
 * the plugin. `path` is `packages["@exact/push"].android.googleServices`, relative to the app, tried before the file
 * beside app.json. Null when neither yields that client. */
export const googleServices = (dir, id, path) => readGoogleServices(dir, id, path).values;

/** Candidate Firebase files consulted for `id` in priority order, up to and including the first match. */
export const googleServicesInputs = (dir, id, path) => readGoogleServices(dir, id, path).files;

/** Binary-input paths for Android's Firebase options when the build uses `@exact/push` or `device.calls-push` (#1326). */
export function androidGoogleServicesInputs(app, { compat, extensions, env = process.env } = {}) {
  const wantsPush = Boolean(extensions?.push);
  const wantsCallsPush = (compat?.reach?.rows ?? []).some((r) => r.grant === 'device.calls-push');
  if (!wantsPush && !wantsCallsPush) return [];
  const development = (compat?.embedded?.trust ?? env.EXACT_UPDATE_TRUST) !== 'production';
  const pick = (name) => {
    const base = app.manifest?.packages?.[name]?.android;
    const ov = development ? app.manifest?.development?.packages?.[name]?.android : undefined;
    return (ov && 'googleServices' in ov ? ov : base)?.googleServices;
  };
  const id = (app.manifest?.host?.android?.id ?? app.manifest?.app?.id ?? app.id ?? '').replaceAll('-', '_');
  return googleServicesInputs(app.dir, id, pick('@exact/push') ?? pick('@exact/calls'));
}

/** Writes the notification resources under `res` (emptied first) and returns what the build says: `null` when the
 * app grants no notifications (`channels` absent), else `{ icon }`, whether the manifest gave a small icon. `channels`
 * is the bake's `reach.androidChannels`; `locales` and `base` its strings tables'; `firebase` is `googleServices`'
 * values, for an app that pushes. Without a `monochrome` icon, `exact_notification` is the platform's generic glyph,
 * so the drawable is there for every app that grants notifications and a manifest fragment can name it (Firebase's
 * `default_notification_icon`). `activities` is the bake's `reach.androidActivities`, each `{ kind, android }`. */
export function androidNotificationResources(manifest, dir, res, { channels, locales, base, firebase = null, activities = null }) {
  rmSync(res, { recursive: true, force: true });
  const usesChannels = Array.isArray(channels);
  if (!usesChannels && manifest.audio_session !== 'playback' && !firebase) return null;
  const write = (path, text) => { mkdirSync(dirname(resolve(res, path)), { recursive: true }); writeFileSync(resolve(res, path), text); };
  if (firebase) write('values/exact_google_services.xml', `<resources>\n${Object.entries(firebase)
    .map(([name, text]) => `    <string name="${name}" translatable="false">${resourceText(text)}</string>\n`).join('')}</resources>\n`);
  if (!usesChannels && manifest.audio_session !== 'playback') return null;
  const icon = notificationIcon(manifest, dir);
  if (icon) for (const [density, image] of Object.entries(icon)) {
    mkdirSync(resolve(res, `drawable-${density}`), { recursive: true });
    writeFileSync(resolve(res, `drawable-${density}`, 'exact_notification.png'), encodePng(image));
  }
  if (icon && manifest.audio_session === 'playback') {
    write('values/exact_playback_icon.xml', '<resources><item type="drawable" name="exact_playback_icon">@drawable/exact_notification</item></resources>\n');
  }
  if (!usesChannels) return null;
  const strings = new Map();
  const items = channels.map((c) => {
    const name = `exact_channel_${c.id}`;
    for (const [field, texts] of [['name', c.name], ['description', c.description]]) {
      if (!texts) continue;
      for (const locale of locales ?? [base]) {
        const folder = valuesDirectory(locale, base);
        if (!strings.has(folder)) strings.set(folder, []);
        strings.get(folder).push(`    <string name="${name}_${field}">${resourceText(texts[locale] ?? texts[base])}</string>`);
      }
    }
    if (c.sound) {
      const raw = resolve(res, 'raw', `${name}${extname(c.sound).toLowerCase()}`);
      mkdirSync(dirname(raw), { recursive: true });
      copyFileSync(resolve(dir, c.sound), raw);
    }
    return `    <channel id="${c.id}" importance="${c.importance}" name="@string/${name}_name"` +
      (c.description ? ` description="@string/${name}_description"` : '') + (c.sound ? ` sound="@raw/${name}"` : '') + ' />';
  });
  for (const [folder, lines] of strings) write(`${folder}/exact_channels.xml`, `<resources>\n${lines.join('\n')}\n</resources>\n`);
  write('xml/exact_channels.xml', `<channels>\n${items.map((l) => `${l}\n`).join('')}</channels>\n`);
  // The live activities Android shows as ongoing notifications, which the reader's `Activities` reads (LLP 1126 D13).
  if (Array.isArray(activities) && activities.length) write('raw/exact_activities.json', `${JSON.stringify(activities)}\n`);
  if (!icon) write('drawable/exact_notification.xml', '<inset xmlns:android="http://schemas.android.com/apk/res/android" android:drawable="@android:drawable/ic_popup_reminder" />\n');
  return { icon: !!icon };
}

/** Shipped Android reader sources, Gradle scripts, and host packagers whose edits require a new APK (LLP 1030.007 §6). */
const ANDROID_READER_INPUTS = [
  'host/android/app/src/main', 'host/android/app/src/car', 'host/android/app/src/compose',
  'host/android/app/src/nocompose', 'host/android/app/src/novideo', 'host/android/app/src/playback', 'host/android/app/src/video',
  'host/android/canvas/src/main', 'host/android/video/src/main', 'host/android/widgets/src/main',
  'host/android/soundarm/sound_arm.c', 'host/android/soundarm/sound_wav.c', 'host/android/soundarm/sound_wav.h',
  'host/apple/soundarm/sound_mixer.c', 'host/apple/soundarm/sound_mixer.h', 'host/apple/soundarm/sound_render.c', 'host/apple/soundarm/sound_render.h',
  'host/android/settings.gradle.kts', 'host/android/build.gradle.kts', 'host/android/gradle.properties',
  'host/android/app/build.gradle.kts', 'host/android/app/proguard-rules.pro', 'host/android/app/proguard-development.pro', 'host/android/app/proguard-legacy.pro',
  'host/android/canvas/build.gradle.kts', 'host/android/canvas/proguard-rules.pro',
  'host/android/video/build.gradle.kts', 'host/android/widgets/build.gradle.kts', 'host/android/widgets/proguard-rules.pro',
  'scripts/agent-android.mjs', 'scripts/android-abi.mjs', 'scripts/android-channels.mjs',
];

/** Binary-input paths for an Android APK build receipt: reader Kotlin/Gradle, app Kotlin/locks, bound package Kotlin, and Firebase config. */
export function androidHostInputs(root, app, { compat, extensions, env = process.env } = {}) {
  const required = ANDROID_READER_INPUTS.map((path) => resolve(root, path));
  const optional = [
    resolve(app.dir, 'modules/android'),
    resolve(app.dir, 'gradle.lockfile'),
    resolve(app.dir, 'gradle-verification.xml'),
    ...androidGoogleServicesInputs(app, { compat, extensions, env }),
  ];
  for (const impl of extensions ? androidImplementations(app.dir, extensions) : []) {
    required.push(...impl.dirs, impl.mavenSource);
  }
  return { required, optional };
}

/** Atomically write Android `.build.json` and packaging receipts after Gradle succeeds. */
export function writeAndroidBakeOutputs(dir, bakes, stringify) {
  mkdirSync(dir, { recursive: true });
  const atomic = (to, data) => { writeFileSync(`${to}.${process.pid}.tmp`, data); renameSync(`${to}.${process.pid}.tmp`, to); };
  for (const r of bakes) {
    const stem = `android-${r.compat.target}`, out = r.androidOut;
    if (out && existsSync(out)) {
      for (const [f, s] of [['compat.json', '.json'], ['app.plan', '.plan'], ['artifacts.json', '.artifacts.json']]) if (existsSync(resolve(out, f))) atomic(resolve(dir, stem + s), readFileSync(resolve(out, f)));
      const map = resolve(out, 'app.plan.map.json'), copy = resolve(dir, `${stem}.plan.map.json`);
      if (existsSync(map)) atomic(copy, readFileSync(map)); else rmSync(copy, { force: true });
    }
    atomic(resolve(dir, `${stem}.build.json`), `${stringify(r)}\n`);
  }
}

/** The receiver that makes the channels again when the app is updated, with no session (D1), inside the manifest
 * fragment's `<application>`. */
export const CHANNELS_RECEIVER = [
  '        <receiver android:name="dev.exact.canvas.Channels$Replaced" android:exported="false">',
  '            <intent-filter>', '                <action android:name="android.intent.action.MY_PACKAGE_REPLACED" />', '            </intent-filter>',
  '        </receiver>',
];
