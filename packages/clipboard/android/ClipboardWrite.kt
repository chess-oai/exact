package exact.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.OperationCanceledException
import android.os.ParcelFileDescriptor
import android.os.TransactionTooLargeException
import android.system.Os
import android.system.OsConstants
import android.util.Base64
import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.Files
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.Locale
import java.util.concurrent.atomic.AtomicReference

// @exact/clipboard's writes on Android (LLP 1133.006 D7, expo/exact#1588).
//
// - One item is one ClipData: `newPlainText` for text, with the app's label, as `copyText` writes it; `newHtmlText` for
//   HTML, sanitized by ClipboardHtml.kt, with the item's plain text or, where it gives none, the text read from the
//   sanitized HTML (Android's clip needs one: `readText()` then answers it, where Apple answers ""); or for an image,
//   one Item(text, html, null, uri) whose URI serves a sanitized PNG read-only from the host's unexported Files
//   provider (`content://<package>.exact.files/clipboard/<name>.png`, bounded to 8 files and 128 MiB).
// - Binder carries the clip in one transaction, whose buffer the process shares with its other calls in flight: 1 MiB of
//   ASCII raised TransactionTooLargeException (LLP 1133.006 D7). After D2's 1 MiB checks, the item's strings (label,
//   plain text, HTML, and image URI) are held to [MOST_PARCEL], counted by [parcelWeight]; over it, or when Binder still
//   refuses the clip, the write fails DataError.
// - Sanitizing HTML and decoding/re-encoding PNGs run on one worker thread. A later write supersedes one still waiting
//   or at work, as does a `copyText` made meanwhile, and only the latest waits its turn.
// - The write makes no focus check: Android lets an app in the background write the clipboard.
// - Under the agent the write lands on the session's clipboard ([AgentClipboard], images in
//   `cacheDir/exact.clipboard.session`), which `copyText` and the reads share, unless `--bind clipboard` or
//   `EXACT_DEVICE=real` asks for the device's.

/** Android's bound on the strings of one clipboard item: the label, the plain text, the HTML, and the image's URI, each
 * counted by [parcelWeight]. Headroom under Binder's shared 1 MiB buffer, not a measured limit. */
internal const val MOST_PARCEL = 256 * 1024

/** D2's bound on an in-memory PNG passed as bytes (2 MiB); larger images must be passed by `app:/` path. */
internal const val MOST_IMAGE_BYTES_INLINE = 2 * 1024 * 1024

/** What [s] costs a parcel: the larger of its UTF-8 bytes (android-35's `ClipData` writes text with `writeString8`)
 * and two bytes for each UTF-16 unit (API 29 writes plain text as UTF-16). A lone surrogate counts as U+FFFD, three
 * bytes, as the web's `TextEncoder` counts it; none counts zero. */
internal fun parcelWeight(s: CharSequence?): Long = if (s == null) 0 else maxOf(utf8Length(s), 2L * s.length)

/** [s]'s length in UTF-8, a lone surrogate counted as U+FFFD. */
internal fun utf8Length(s: CharSequence): Long {
    var n = 0L
    var i = 0
    while (i < s.length) {
        val c = s[i].code
        n += when {
            c < 0x80 -> 1
            c < 0x800 -> 2
            Character.isHighSurrogate(s[i]) && i + 1 < s.length && Character.isLowSurrogate(s[i + 1]) -> { i++; 4 }
            else -> 3
        }
        i++
    }
    return n
}

/** The types Android writes. The `writeSupport` answer gives them. */
internal val WRITE_TYPES = listOf("text/plain", "text/html", "image/png")

internal const val OVER_PARCEL = "the clipboard item is over Android's 256 KiB bound"

/** Writes prepare here, one at a time: sanitizing and PNG decoding wait for the last one. */
internal val writeWorker: java.util.concurrent.ExecutorService =
    java.util.concurrent.Executors.newSingleThreadExecutor { Thread(it, "exact.clipboard.write").apply { isDaemon = true } }
private val ui = Handler(Looper.getMainLooper())

/** The image input on a clipboard item: either an admitted `app:/` path or decoded inline bytes. */
private sealed class ImageSource {
    class Path(val path: String) : ImageSource()
    class Bytes(val bytes: ByteArray) : ImageSource()
}

/** What the app asked to write, checked for its shape. */
private class Item(val text: String?, val html: String?, val image: ImageSource?)

/** What lands: the plain text (the item's, else read from its HTML when HTML is present), sanitized HTML, and sanitized PNG. */
private class Prepared(val text: String?, val html: String?, val image: SanitizedPng?) {
    fun discard() { image?.file?.delete() }
}

/** The writes of one module, in call order (LLP 1133.006 D2): a later write supersedes one not yet landed, which fails
 * AbortError, and only the latest waits its turn at the worker. Answered on the main thread. */
internal class Writer(private val context: ExtensionContext) {
    private val app = context.application
    private var writes = 0
    /** The write the app still awaits (main-thread owned). */
    private var inFlight: Write? = null
    /** Volatile mirror of [inFlight] so an off-thread write-order advance can cancel its signal at once. */
    @Volatile private var currentWrite: Write? = null
    /** The latest write that waits for the worker; the one it replaced was answered when it was superseded. */
    private val waiting = AtomicReference<Write?>()

    private class Write(val ticket: Long, val request: Int?, val item: Item, val reply: (JSONObject) -> Unit) {
        val signal = CancellationSignal()
    }

    private val orderListener: (Long) -> Unit = { latest ->
        val current = currentWrite
        if (current != null && current.ticket < latest) {
            current.signal.cancel()
            ui.post { supersedeOlder(latest) }
        }
    }

    init {
        AgentClipboard.addOrderListener(orderListener)
    }

    private fun supersedeOlder(latest: Long) {
        val w = inFlight ?: return
        if (w.ticket >= latest) return
        inFlight = null
        currentWrite = null
        waiting.compareAndSet(w, null)
        w.signal.cancel()
        w.reply(refusal("AbortError", "a later write superseded it"))
    }

    private fun say(line: String) = context.log("clipboard: $line")

    /** A refusal as the binding rejects it, journaled. */
    private fun refusal(code: String, message: String): JSONObject {
        say("write refused: $code ($message)")
        return refused(code, message)
    }

    fun later(name: String, args: JSONObject, request: Int?, reply: (JSONObject) -> Unit) {
        val data = args.opt("data")
        val reserved = args.optString("exact:clipboardOrder", "").toLongOrNull()
        when (name) {
            "write" -> write(data as? JSONArray ?: return reply(refusal("TypeError", "write takes a list of ClipboardItem")), reserved, request, reply)
            "writeText" -> {
                val text = data as? String ?: return reply(refusal("TypeError", "writeText takes a string"))
                write(JSONArray().put(JSONObject().put("text/plain", text)), reserved, request, reply)
            }
        }
    }

    /** The send numbered [request] was let go: its write lands nothing. */
    fun cancel(request: Int) {
        val w = inFlight ?: return
        if (w.request != request) return
        inFlight = null
        currentWrite = null
        waiting.compareAndSet(w, null)
        w.signal.cancel()
        w.reply(refusal("AbortError", "the call was let go"))
    }

    /** Session teardown: cancel any write still in flight so no stale clip lands after destroy. */
    fun destroy() {
        AgentClipboard.removeOrderListener(orderListener)
        val w = inFlight ?: return
        inFlight = null
        currentWrite = null
        waiting.set(null)
        w.signal.cancel()
        w.reply(refusal("AbortError", "the session ended"))
    }

    private fun write(items: JSONArray, reserved: Long?, request: Int?, reply: (JSONObject) -> Unit) {
        // Chrome resolves an empty write and leaves the clipboard as it was.
        if (items.length() == 0) return reply(JSONObject())
        if (items.length() > 1) return reply(refusal("NotAllowedError", "Support for multiple ClipboardItems is not implemented."))
        val record = items.opt(0) as? JSONObject
        if (record == null || record.length() == 0) return reply(refusal("TypeError", "a ClipboardItem has at least one type"))
        record.keys().asSequence().sorted().firstOrNull { it !in WRITE_TYPES }?.let {
            return reply(refusal("NotAllowedError", "Type $it not supported on write."))
        }
        var text: String? = null
        if (record.has("text/plain")) {
            text = record.opt("text/plain") as? String ?: return reply(refusal("TypeError", "text/plain is a string"))
            if (utf8Length(text) > MAX_TEXT) return reply(refusal("DataError", "text/plain is over 1 MiB"))
        }
        var html: String? = null
        if (record.has("text/html")) {
            html = record.opt("text/html") as? String ?: return reply(refusal("TypeError", "text/html is a string"))
            if (utf8Length(html) > MAX_TEXT) return reply(refusal("DataError", "text/html is over 1 MiB"))
        }
        var image: ImageSource? = null
        if (record.has("image/png")) {
            val raw = record.opt("image/png")
            image = if (raw is String) {
                ImageSource.Path(raw)
            } else if (raw is JSONObject) {
                val b64 = raw.opt("base64") as? String
                    ?: return reply(refusal("TypeError", "image/png is an app:/ path or bytes"))
                if (b64.length > 4 * 1024 * 1024) {
                    return reply(refusal("DataError", "image/png is over 2 MiB as bytes: pass an app:/ path"))
                }
                val bytes = try {
                    Base64.decode(b64, Base64.DEFAULT)
                } catch (_: IllegalArgumentException) {
                    return reply(refusal("TypeError", "image/png is an app:/ path or bytes"))
                }
                if (bytes.size > MOST_IMAGE_BYTES_INLINE) {
                    return reply(refusal("DataError", "image/png is over 2 MiB as bytes: pass an app:/ path"))
                }
                ImageSource.Bytes(bytes)
            } else {
                return reply(refusal("TypeError", "image/png is an app:/ path or bytes"))
            }
        }
        if (html == null && image == null && parcelWeight(label()) + parcelWeight(text) > MOST_PARCEL) {
            return reply(refusal("DataError", OVER_PARCEL))
        }
        // This write supersedes any older pending write across package writes and native copies (D2).
        val ticket = if (reserved != null) {
            if (!AgentClipboard.isCurrentWrite(reserved)) {
                return reply(refusal("AbortError", "a later write superseded it"))
            }
            reserved
        } else {
            AgentClipboard.beginWrite(waiting = false, notify = false)
        }
        val w = Write(ticket, request, Item(text, html, image), reply)
        val previous = inFlight
        inFlight = w
        currentWrite = w
        if (previous != null) {
            previous.signal.cancel()
            waiting.compareAndSet(previous, null)
            previous.reply(refusal("AbortError", "a later write superseded it"))
        }
        if (html == null && image == null) return finish(w, Result.success(Prepared(text!!, null, null)))
        waiting.set(w)
        writeWorker.execute(::work)
    }

    /** The worker's turn: the latest waiting write, sanitized, answered on the main thread. */
    private fun work() {
        val w = waiting.getAndSet(null) ?: return
        if (w.signal.isCanceled) return
        val result = runCatching { prepare(w.item, w.signal) }
        if (w.signal.isCanceled) {
            result.getOrNull()?.discard()
            return
        }
        ui.post { finish(w, result) }
    }

    private fun prepare(item: Item, signal: CancellationSignal): Prepared {
        var finalText = item.text
        var cleanHtml: String? = null
        if (item.html != null) {
            // The tokenizer checks between links, so a cancelled or superseded write stops there.
            val clean = try {
                sanitizeHtml(item.html) { signal.throwIfCanceled() }
            } catch (e: HtmlRefusal) {
                throw Refusal("NotAllowedError", "could not sanitize text/html: ${e.message}")
            }
            if (utf8Length(clean.html) > MAX_TEXT) throw Refusal("DataError", "sanitized text/html is over 1 MiB")
            // An item's own plain text wins over the text read from its HTML.
            finalText = item.text ?: clean.text
            cleanHtml = clean.html
        }
        val cleanImage = item.image?.let { prepareImage(it, signal) }
        return Prepared(finalText, cleanHtml, cleanImage)
    }

    private fun prepareImage(source: ImageSource, signal: CancellationSignal): SanitizedPng {
        signal.throwIfCanceled()
        val temp = File.createTempFile("clipboard-write-src-", null, app.cacheDir)
        try {
            when (source) {
                is ImageSource.Bytes -> temp.writeBytes(source.bytes)
                is ImageSource.Path -> copyAppFile(source.path, temp, signal)
            }
            return try {
                sanitizeWritePng(temp, app.cacheDir, signal)
            } catch (e: OverLimit) {
                throw Refusal("DataError", e.message ?: "image/png is over the limit")
            } catch (e: InvalidImage) {
                throw Refusal("DataError", e.message ?: "not a PNG")
            } catch (e: IOException) {
                throw Refusal("NotReadableError", e.message ?: "could not read clipboard image")
            }
        } finally {
            temp.delete()
        }
    }

    private fun copyAppFile(path: String, dest: File, signal: CancellationSignal) {
        val pfd = context.openRead(path) ?: throw Refusal("NotFoundError", "no file at $path")
        pfd.use { descriptor ->
            val stat = try {
                Os.fstat(descriptor.fileDescriptor)
            } catch (_: Exception) {
                throw Refusal("NotReadableError", "$path could not be read")
            }
            if (stat.st_mode != 0 && !OsConstants.S_ISREG(stat.st_mode)) {
                throw Refusal("NotReadableError", "$path is not a file")
            }
            val tooLarge = "too large: $path is over 64 MiB"
            val declaredSize = maxOf(stat.st_size, descriptor.statSize)
            if (declaredSize > MAX_IMAGE_BYTES) throw Refusal("DataError", tooLarge)
            try {
                ParcelFileDescriptor.AutoCloseInputStream(descriptor).use { input ->
                    dest.outputStream().buffered().use { output ->
                        val buffer = ByteArray(32 * 1024)
                        var copied = 0L
                        while (true) {
                            signal.throwIfCanceled()
                            val n = input.read(buffer)
                            if (n < 0) break
                            copied += n
                            if (copied > MAX_IMAGE_BYTES) throw Refusal("DataError", tooLarge)
                            output.write(buffer, 0, n)
                        }
                    }
                }
            } catch (e: Refusal) {
                throw e
            } catch (e: OperationCanceledException) {
                throw e
            } catch (_: IOException) {
                throw Refusal("NotReadableError", "$path could not be read")
            }
        }
    }

    private class Refusal(val code: String, override val message: String) : Exception(message)

    private fun finish(w: Write, result: Result<Prepared>) {
        if (inFlight !== w) {
            result.getOrNull()?.discard()
            return
        }
        inFlight = null
        currentWrite = null
        val answer = result.fold({ ready ->
            if (!AgentClipboard.isCurrentWrite(w.ticket)) {
                ready.discard()
                refusal("AbortError", "a later write superseded it")
            } else {
                land(w.ticket, w.item, ready)
            }
        }, { e ->
            when (e) {
                is Refusal -> refusal(e.code, e.message)
                is OperationCanceledException -> refusal("AbortError", "a later write superseded it")
                else -> refusal("UnknownError", "could not write the clipboard item: $e")
            }
        })
        w.reply(answer)
    }

    /** The app's name, which `copyText` labels its clip with too. */
    private fun label(): CharSequence = app.applicationInfo.loadLabel(app.packageManager)

    /** The clipboard written now, and what state discloses of the write. */
    private fun land(ticket: Long, item: Item, ready: Prepared): JSONObject {
        val label = label()
        val text = ready.text
        val html = ready.html
        val image = ready.image
        val agent = AgentClipboard.active
        var consumed = false
        try {
            val platformTypes: List<String>
            if (agent) {
                if (parcelWeight(label) + parcelWeight(text) + parcelWeight(html) > MOST_PARCEL) {
                    return refusal("DataError", OVER_PARCEL)
                }
                val sessionFile = image?.let {
                    Files.storeSessionClipboardPng(app, it.file)
                        ?: return refusal("UnknownError", "could not store clipboard image")
                }
                consumed = true
                val published = AgentClipboard.publish(ticket) {
                    AgentClipboard.put(text, html, sessionFile)
                    true
                }
                if (!published) {
                    sessionFile?.delete()
                    return refusal("AbortError", "a later write superseded it")
                }
                platformTypes = buildPlatformTypes(item, html, image != null)
            } else {
                val staged = image?.let {
                    Files.stageClipboardPng(app, it.file)
                        ?: return refusal("UnknownError", "could not stage clipboard image")
                }
                consumed = staged != null
                if (parcelWeight(label) + parcelWeight(text) + parcelWeight(html) + parcelWeight(staged?.uri?.toString()) > MOST_PARCEL) {
                    staged?.discard()
                    return refusal("DataError", OVER_PARCEL)
                }
                val clip = when {
                    staged != null -> {
                        val mimes = buildPlatformTypes(item, html, true).toTypedArray()
                        ClipData(label, mimes, ClipData.Item(text, html, null, staged.uri))
                    }
                    html != null -> ClipData.newHtmlText(label, text!!, html)
                    else -> ClipData.newPlainText(label, text!!)
                }
                var writeError: JSONObject? = null
                val published = AgentClipboard.publish(ticket) {
                    try {
                        app.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
                        true
                    } catch (_: SecurityException) {
                        writeError = refusal("NotAllowedError", "clipboard access was denied")
                        false
                    } catch (e: RuntimeException) {
                        // ClipboardManager rethrows Binder's RemoteException as the cause of a RuntimeException.
                        writeError = if (generateSequence(e as Throwable) { it.cause }.any { it is TransactionTooLargeException })
                            refusal("DataError", "the clipboard item is too large for Binder")
                        else refusal("UnknownError", "could not write the clipboard item")
                        false
                    }
                }
                if (!published) {
                    staged?.discard()
                    return writeError ?: refusal("AbortError", "a later write superseded it")
                }
                if (staged != null) Files.commitClipboardPng(app, staged)
                val description = clip.description
                platformTypes = (0 until description.mimeTypeCount).map(description::getMimeType)
            }
            writes++
            val types = listOfNotNull(
                item.text?.let { "text/plain" },
                item.html?.let { "text/html" },
                image?.let { "image/png" },
            )
            val shown = JSONObject()
                .put("types", JSONArray(types))
                .put("pasteboard", if (agent) "memory" else "ClipboardManager")
                .put("platformTypes", JSONArray(platformTypes))
            if (text != null) {
                shown.put("text", text.take(200).let { if (it.lastOrNull()?.isHighSurrogate() == true) it.dropLast(1) else it })
            }
            if (image != null) {
                shown.put("image", JSONObject()
                    .put("width", image.width)
                    .put("height", image.height)
                    .put("bytes", image.bytes)
                    .put("sha256", image.sha256))
                val other = types.filter { it != "image/png" }.joinToString("") { " and $it" }
                say("wrote image/png ${image.width}×${image.height} (${String.format(Locale.US, "%,d", image.bytes)} bytes)$other")
            } else if (html == null) {
                say("wrote text/plain (${utf8Length(text!!)} bytes)")
            } else {
                say("wrote ${types.joinToString(" and ")}")
            }
            // The agent's view of the module (`state.extensions.clipboard.implementation`, LLP 1133.006 §7 item 3).
            context.state(JSONObject().put("writes", writes).put("lastWrite", shown))
            return JSONObject()
        } finally {
            if (!consumed) ready.discard()
        }
    }

    private fun buildPlatformTypes(item: Item, html: String?, hasImage: Boolean): List<String> = when {
        hasImage -> buildList {
            add("image/png")
            if (html != null) add(ClipDescription.MIMETYPE_TEXT_HTML)
            if (item.text != null) add(ClipDescription.MIMETYPE_TEXT_PLAIN)
        }
        html != null -> listOf(ClipDescription.MIMETYPE_TEXT_HTML)
        else -> listOf(ClipDescription.MIMETYPE_TEXT_PLAIN)
    }
}
