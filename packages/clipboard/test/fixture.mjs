// The conformance fixture (LLP 1133.001 D7, LLP 1133.006 §9 stage 1 item 7):
// an app `exact new` made outside the repo, its files replaced by
// `fixture/`'s, depending on this package by `file:` and installed.
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';

export const here = import.meta.dir, pkg = resolve(here, '..'), root = resolve(pkg, '../..');

export const run = (cmd, args, cwd, env = process.env) => {
  const r = spawnSync(cmd, args, { cwd, env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 64 << 20 });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')}: ${r.stdout}\n${r.stderr}`);
  return r.stdout;
};

/** A fixture `EXACT_CLIPBOARD_FIXTURE` names is refreshed and kept, so its native build is paid once while iterating. */
const kept = process.env.EXACT_CLIPBOARD_FIXTURE;

// The device drive reads the platform's own clip with this module, to see the HTML the package's `read()` does not
// return and inspect the Files content URI and pixels written for `image/png`.
const clipboardReceiver = `package exact.app

import android.content.ClipboardManager
import android.graphics.BitmapFactory
import android.graphics.Color
import dev.exact.canvas.ExactModule
import dev.exact.canvas.ExactReply
import org.json.JSONObject

class Module : ExactModule() {
    override fun later(request: JSONObject, reply: ExactReply) {
        val activity = checkNotNull(context.activity)
        check(activity.hasWindowFocus()) { "the clipboard receiver needs window focus" }
        val clip = checkNotNull(activity.getSystemService(ClipboardManager::class.java).primaryClip)
        val item = clip.getItemAt(0)
        when (request.getString("representation")) {
            "text/html" -> reply.send(JSONObject().put("text", checkNotNull(item.htmlText) { "the item has no HTML" }))
            "image/png" -> {
                val uri = checkNotNull(item.uri) { "the item has no URI" }
                val mime = activity.contentResolver.getType(uri) ?: ""
                val bytes = checkNotNull(activity.contentResolver.openInputStream(uri)) { "could not open $uri" }.use { it.readBytes() }
                val bitmap = checkNotNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size)) { "could not decode $uri" }
                val px = bitmap.getPixel(0, 0)
                val hasTextChunk = bytes.toString(Charsets.ISO_8859_1).contains("tEXt")
                val mimes = (0 until clip.description.mimeTypeCount).joinToString(",") { clip.description.getMimeType(it) }
                val summary = listOf(
                    uri.toString(),
                    mime,
                    mimes,
                    "\${bitmap.width}x\${bitmap.height}",
                    "\${Color.red(px)},\${Color.green(px)},\${Color.blue(px)}",
                    if (hasTextChunk) "tEXt" else "clean",
                    item.text?.toString() ?: "",
                ).joinToString("|")
                bitmap.recycle()
                reply.send(JSONObject().put("text", summary))
            }
            else -> error("unknown clipboard representation")
        }
    }
}
`;

/** The fixture app's directory and its bundle id. */
export function makeFixture({ android = false } = {}) {
  const reuse = kept && existsSync(join(kept, 'app.json'));
  const app = reuse ? resolve(kept) : kept ? resolve(kept) : join(mkdtempSync(join(tmpdir(), 'exact-clipboard-')), 'clipfixture');
  if (!reuse) run('bun', [resolve(root, 'scripts/exact.mjs'), 'new', app, '--with', android ? 'ios,mac,android' : 'ios,mac'], root);
  for (const f of ['app.contract', 'app.ts', 'strings']) cpSync(join(here, 'fixture', f), join(app, f), { recursive: true });
  if (android) {
    mkdirSync(join(app, 'modules/android'), { recursive: true });
    writeFileSync(join(app, 'modules/android/Module.kt'), clipboardReceiver);
  }
  rmSync(join(app, 'app.test.contract'), { force: true });
  const appManifest = JSON.parse(readFileSync(join(app, 'app.json'), 'utf8'));
  // The Android drives run on API 29 as well as 34 and 37; `exact new`'s default minimum is Android 12 (API 31).
  if (android && appManifest.host?.android?.minimumOS !== '10') {
    appManifest.host = { ...appManifest.host, android: { ...appManifest.host?.android, minimumOS: '10' } };
    writeFileSync(join(app, 'app.json'), `${JSON.stringify(appManifest, null, 2)}\n`);
  }
  const id = appManifest.app.id;
  writeFileSync(join(app, 'app.ts'), readFileSync(join(app, 'app.ts'), 'utf8').replace('__APP_ID__', id));
  const manifest = JSON.parse(readFileSync(join(app, 'package.json'), 'utf8'));
  manifest.dependencies = { ...manifest.dependencies, '@exact/clipboard': `file:${pkg}` };
  writeFileSync(join(app, 'package.json'), JSON.stringify(manifest, null, 2));
  run('bun', ['install'], app);
  return { app, id };
}

/** Remove the fixture, unless it is the one `EXACT_CLIPBOARD_FIXTURE` keeps. */
export const discard = app => { if (resolve(app) !== resolve(kept ?? '')) rmSync(dirname(app), { recursive: true, force: true }); };

/** The text a `tree` shows for each node of `testId`, in order. */
export const shown = (out, testId) => [...out.matchAll(new RegExp(`\\[${testId}\\] "((?:[^"\\\\]|\\\\.)*)"`, 'g'))].map(m => m[1]);

/** Each button the fixture has, what it answers, and what the write leaves in `lastWrite` (null: nothing new). */
export const KINDS = [
  ['png', 'ok png', { types: ['image/png'], image: { width: 8, height: 8 } }],
  ['png-bytes', 'ok png-bytes', { types: ['image/png'], image: { width: 8, height: 8 } }],
  ['apng', 'ok apng', { types: ['image/png'], image: { width: 8, height: 8 } }],
  ['text', 'ok text', { types: ['text/plain'], text: 'Copied from the fixture' }],
  ['html', 'ok html', { types: ['text/plain', 'text/html'], text: 'Plain fallback' }],
  ['html-only', 'ok html-only', { types: ['text/html'] }],
  ['both', 'ok both', { types: ['text/plain', 'image/png'], text: 'https://example.com/red.png', image: { width: 8, height: 8 } }],
  ['bad', 'DataError: clipboard.write: DataError: not a PNG', null],
  ['large', 'DataError: clipboard.write: DataError: too large: 9000×9000 is over 64,000,000 pixels', null],
  ['big-bytes', 'DataError: clipboard.write: image/png is 2097153 bytes, over 2097152: pass an app:/ path', null],
  ['race', 'AbortError: clipboard.write: a later call superseded it | B ok', { types: ['text/plain'], text: 'B' }],
  ['overflow', 'DataError: clipboard.write: DataError: not a PNG', null],
  ['long-text', 'DataError: clipboard.write: text/plain is 1048577 bytes, over 1048576', null],
  ['refused-first', 'A ok | DataError: clipboard.write: image/png is 2097153 bytes, over 2097152: pass an app:/ path', { types: ['text/plain'], text: 'A' }],
  ['empty', 'ok empty', null],
  ['two', 'NotAllowedError: clipboard.write: NotAllowedError: Support for multiple ClipboardItems is not implemented.', null],
  ['jpeg', 'NotAllowedError: clipboard.write: NotAllowedError: Type image/jpeg not supported on write.', null],
  ['nested', 'TypeError: ClipboardItem: an empty dictionary', null],
];

/** A suite's PASS or FAIL line; `failed()` counts the FAILs. */
export function checker() {
  let failures = 0;
  const check = (where, name, ok, detail) => {
    if (!ok) failures++;
    console.log(`${ok ? 'PASS' : 'FAIL'} ${where} ${name}${ok ? '' : `: ${detail}`}`);
  };
  return { check, failed: () => failures };
}
