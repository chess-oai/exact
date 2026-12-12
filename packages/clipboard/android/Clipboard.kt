package exact.clipboard

import android.app.Activity
import android.app.AppOpsManager
import android.app.Application
import android.app.KeyguardManager
import android.companion.virtual.VirtualDeviceManager
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.AssetFileDescriptor
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.OperationCanceledException
import android.os.PersistableBundle
import android.os.Process
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import android.system.StructPollfd
import android.view.Display
import android.view.View
import android.view.ViewTreeObserver
import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.Cause
import dev.exact.canvas.ExactExtension
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.Files
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.lang.ref.WeakReference
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.SynchronousQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReferenceArray

internal const val MAX_TEXT = 1024 * 1024
internal const val PROVIDER_TIMEOUT_MS = 1500L
private const val MAX_PENDING_PROBES = 64
private const val MAX_EXTRAS_DEPTH = 8
private const val MAX_EXTRAS_ENTRIES = 256
private const val FOREGROUND_FOCUS_TIMEOUT_MS = 1000L
internal class OverLimit(message: String) : java.io.IOException(message)
internal class InvalidImage(message: String) : java.io.IOException(message)
internal fun refused(code: String, message: String) = JSONObject().put("error", code).put("message", message)
private fun tooLarge() = refused("DataError", "text/plain is over 1 MiB")
internal fun denied() = refused("NotAllowedError", "clipboard access was denied")
private fun answer(value: Any) = JSONObject().put("exact:answer", value)
private val main = Handler(Looper.getMainLooper())

// A provider can ignore cancellation during open. Limit how many threads it can keep.
private val workers = ThreadPoolExecutor(0, 4, 10, TimeUnit.SECONDS, SynchronousQueue())
private val api34 get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

@android.annotation.TargetApi(34)
private object VirtualDevices {
    fun ambiguous(a: Activity): Boolean =
        a.deviceId != Context.DEVICE_ID_DEFAULT ||
            a.getSystemService(VirtualDeviceManager::class.java)?.virtualDevices?.isNotEmpty() == true
}

private class ClipStamp(val empty: Boolean, val digest: ByteArray, val status: Int) {
    companion object {
        private val EMPTY = ClipStamp(true, ByteArray(0), -1)

        // Derive a session-local fingerprint purely from ClipDescription metadata without reading
        // clip items or registering OnPrimaryClipChangedListener (which notes READ_CLIPBOARD).
        fun of(d: ClipDescription?): ClipStamp {
            if (d == null) return EMPTY
            val md = MessageDigest.getInstance("SHA-256")
            val num = ByteBuffer.allocate(8)
            fun tag(b: Int) = md.update(b.toByte())
            fun putInt(v: Int) { num.clear(); num.putInt(v); md.update(num.array(), 0, 4) }
            fun putLong(v: Long) { num.clear(); num.putLong(v); md.update(num.array(), 0, 8) }
            fun putBool(v: Boolean) = tag(if (v) 1 else 0)
            fun putStr(s: String) {
                val bytes = s.toByteArray(Charsets.UTF_8)
                putInt(bytes.size)
                md.update(bytes)
            }
            putLong(d.timestamp)
            val mimes = d.mimeTypeCount
            putInt(mimes)
            for (i in 0 until mimes) putStr(d.getMimeType(i))
            val label = d.label?.toString()
            if (label == null) tag(0) else { tag(1); putStr(label) }
            putBool(Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && d.isStyledText)
            val extras = d.extras
            if (extras == null || extras.isEmpty) {
                tag(0)
            } else {
                tag(1)
                var budget = MAX_EXTRAS_ENTRIES
                fun writeBundle(b: PersistableBundle, depth: Int) {
                    if (depth >= MAX_EXTRAS_DEPTH || budget <= 0) {
                        tag(0x7f)
                        return
                    }
                    val keys = b.keySet().sorted()
                    putInt(keys.size)
                    for (k in keys) {
                        if (budget <= 0) { tag(0x7f); return }
                        budget--
                        putStr(k)
                        @Suppress("DEPRECATION")
                        when (val v = b.get(k)) {
                            null -> tag(0)
                            is Boolean -> { tag(1); putBool(v) }
                            is Int -> { tag(2); putInt(v) }
                            is Long -> { tag(3); putLong(v) }
                            is Double -> { tag(4); putLong(java.lang.Double.doubleToLongBits(v)) }
                            is String -> { tag(5); putStr(v) }
                            is BooleanArray -> {
                                tag(6); putInt(v.size)
                                val take = minOf(v.size, budget)
                                for (i in 0 until take) { budget--; putBool(v[i]) }
                                if (take < v.size) tag(0x7f)
                            }
                            is IntArray -> {
                                tag(7); putInt(v.size)
                                val take = minOf(v.size, budget)
                                for (i in 0 until take) { budget--; putInt(v[i]) }
                                if (take < v.size) tag(0x7f)
                            }
                            is LongArray -> {
                                tag(8); putInt(v.size)
                                val take = minOf(v.size, budget)
                                for (i in 0 until take) { budget--; putLong(v[i]) }
                                if (take < v.size) tag(0x7f)
                            }
                            is DoubleArray -> {
                                tag(9); putInt(v.size)
                                val take = minOf(v.size, budget)
                                for (i in 0 until take) { budget--; putLong(java.lang.Double.doubleToLongBits(v[i])) }
                                if (take < v.size) tag(0x7f)
                            }
                            is Array<*> -> {
                                tag(10); putInt(v.size)
                                val take = minOf(v.size, budget)
                                for (i in 0 until take) {
                                    budget--
                                    val elem = v[i]
                                    if (elem == null) tag(0) else { tag(1); putStr(elem.toString()) }
                                }
                                if (take < v.size) tag(0x7f)
                            }
                            is PersistableBundle -> { tag(11); writeBundle(v, depth + 1) }
                            else -> { tag(12); putStr(v.javaClass.name); putStr(v.toString()) }
                        }
                    }
                }
                writeBundle(extras, 0)
            }
            val status = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) d.classificationStatus else -1
            return ClipStamp(false, md.digest(), status)
        }
    }
}

class ClipboardModule(context: ExtensionContext) : ExactExtension(context) {
    companion object {
        /** What a write takes on Android (expo/exact#1588): text, HTML, PNG, and promised data.
         * A bake serving several hosts asks it when `write` is called (the `writeSupport` precondition). */
        internal fun writeSupport(): JSONObject = JSONObject().put("types", JSONArray(WRITE_TYPES)).put("promised", true)

        /** The synchronous forms, answered on the calling thread without the module ([dev.exact.canvas.SynchronousExtension]). */
        fun read(app: Context, request: JSONObject): JSONObject? {
            if (!request.isNull("owner")) return null
            return when (request.opt("sync") as? String) {
                "writeSupportSync" -> writeSupport()
                "writeOrder" -> {
                    val args = request.optJSONObject("args")
                    val check = args?.optString("order", "")?.toLongOrNull()
                    if (check != null) {
                        JSONObject().put("current", AgentClipboard.isCurrentWrite(check))
                    } else {
                        val waiting = args?.optBoolean("waiting", false) == true
                        JSONObject().put("order", AgentClipboard.beginWrite(waiting = waiting, notify = false).toString())
                    }
                }
                else -> null
            }
        }
    }

    private class HeldProbe(val key: Any, val name: String, val args: JSONObject, val request: Int?, val reply: (JSONObject) -> Unit)
    private class EmptyWait(val key: Any, val type: String?, val reply: (JSONObject) -> Unit)
    private class EmptyBatch(val activity: WeakReference<Activity>, val epoch: Int, val waiters: MutableList<EmptyWait> = mutableListOf())
    private val pending = mutableMapOf<Any, () -> Unit>()
    private val heldEntry = mutableListOf<HeldProbe>()
    private val emptyBatches = mutableListOf<EmptyBatch>()
    private var watchedFocus: Pair<WeakReference<View>, () -> Unit>? = null
    private var observed: ClipStamp? = null
    private var changeGeneration = -1L
    private var paused = !context.resumed
    private var entering = false
    private var entryActivity: WeakReference<Activity>? = null
    private var entryLifecycleRegistered = false
    private var emptyFlushPosted = false
    private var fgEpoch = 0
    private var destroyed = false
    private val emptyFlush = Runnable { flushEmpty() }
    private val entryTimeout = Runnable { abortEntry() }
    private val entryCallbacks = object : Application.ActivityLifecycleCallbacks {
        override fun onActivityStarted(a: Activity) { if (entering && a === context.activity) armEntry(a) }
        override fun onActivityResumed(a: Activity) {
            if (!entering || a !== context.activity) return
            armEntry(a)
            if (focused(a) != null) settleEntry()
        }
        override fun onActivityPaused(a: Activity) { if (entering && a === entryActivity?.get()) abortEntry() }
        override fun onActivityStopped(a: Activity) { if (entering && a === entryActivity?.get()) abortEntry() }
        override fun onActivityDestroyed(a: Activity) { if (entering && a === entryActivity?.get()) abortEntry() }
        override fun onActivityCreated(a: Activity, b: android.os.Bundle?) {}
        override fun onActivitySaveInstanceState(a: Activity, b: android.os.Bundle) {}
    }
    init {
        val a = context.activity
        if (context.foreground && a != null && context.awaitingWindowFocus) beginEntry(a)
    }
    private val writer = Writer(context)
    override fun later(name: String, args: JSONObject, reply: (JSONObject) -> Unit) = later(name, args, null, Cause.none, reply)
    override fun later(name: String, args: JSONObject, preferred: Any?, cause: Cause, reply: (JSONObject) -> Unit) = when (name) {
        "has", "changeCount" -> probe(name, args, cause.request, reply)
        "write", "writeText" -> writer.later(name, args, cause.request, reply)
        "writeSupport" -> reply(writeSupport())
        else -> read(name, args, cause.request, reply)
    }
    override fun cancel(request: Int) {
        pending.remove(request)?.invoke()
        writer.cancel(request)
    }
    override fun paused() { if (destroyed) return; paused = true; fgEpoch++; abortEntry() }
    override fun resumed() {
        if (destroyed) return
        paused = false
        val a = context.activity
        if (a == null) {
            abortEntry()
        } else if (a.window?.decorView?.hasWindowFocus() == true) {
            if (entering) settleEntry()
        } else if (entering || (context.foreground && context.awaitingWindowFocus)) {
            if (entering) armEntry(a) else beginEntry(a)
        }
    }
    override fun foreground(shown: Boolean) {
        if (destroyed) return
        if (!shown) {
            fgEpoch++
            abortEntry()
            return
        }
        val a = context.activity
        if (focused(a) != null) {
            settleEntry()
        } else if (a == null || context.awaitingWindowFocus) {
            beginEntry(a)
        } else {
            abortEntry()
        }
    }
    override fun destroy(done: () -> Unit) {
        if (destroyed) return done()
        destroyed = true
        clearEntry(deny = false)
        emptyBatches.clear()
        emptyFlushPosted = false
        main.removeCallbacks(emptyFlush)
        pending.values.toList().also { pending.clear() }.forEach { it() }
        writer.destroy()
        watchFocus(null)
        done()
    }
    private fun pendingProbes() = heldEntry.size + emptyBatches.sumOf { it.waiters.size }
    private fun armEntry(a: Activity?) {
        if (a != null) {
            entryActivity = WeakReference(a)
            watchFocus(a.window?.decorView)
        }
        if (!entryLifecycleRegistered) {
            (context.application.applicationContext as? Application)?.let {
                it.registerActivityLifecycleCallbacks(entryCallbacks)
                entryLifecycleRegistered = true
            }
        }
    }
    private fun beginEntry(a: Activity?) {
        entering = true
        armEntry(a)
        main.removeCallbacks(entryTimeout)
        main.postDelayed(entryTimeout, FOREGROUND_FOCUS_TIMEOUT_MS)
    }
    private fun clearEntry(deny: Boolean) {
        entering = false
        entryActivity = null
        main.removeCallbacks(entryTimeout)
        if (entryLifecycleRegistered) {
            entryLifecycleRegistered = false
            (context.application.applicationContext as? Application)?.unregisterActivityLifecycleCallbacks(entryCallbacks)
        }
        val queued = heldEntry.toList()
        heldEntry.clear()
        for (h in queued) {
            if (pending.remove(h.key) != null && deny && !destroyed) h.reply(denied())
        }
    }
    private fun abortEntry() = clearEntry(deny = true)
    private fun settleEntry() {
        val queued = heldEntry.toList()
        heldEntry.clear()
        clearEntry(deny = false)
        for (h in queued) {
            if (destroyed) return
            if (pending.remove(h.key) != null) probe(h.name, h.args, h.request, h.reply)
        }
    }
    private fun onFocusGain() {
        if (entering && context.resumed && !paused) settleEntry()
    }
    private fun onFocusLost() {
        fgEpoch++
        abortEntry()
    }
    private fun watchFocus(view: View?) {
        if (view != null && watchedFocus?.first?.get() === view) return
        watchedFocus?.let { fgEpoch++; it.second() }
        watchedFocus = view?.let { WeakReference(it) to it.watchFocus({ watchFocus(null); abortEntry() }, ::onFocusGain, ::onFocusLost) }
        if (view == null) fgEpoch++
    }
    private fun clipboardManager(a: Activity): ClipboardManager {
        val ctx = if (api34) context.application.createDeviceContext(a.deviceId) else context.application
        return ctx.getSystemService(ClipboardManager::class.java)
            ?: throw IllegalStateException("clipboard unavailable")
    }
    private fun focused(a: Activity?) = a?.takeIf {
        context.foreground && context.resumed && !paused && it.window?.decorView?.hasWindowFocus() == true && try {
            it.getSystemService(KeyguardManager::class.java)?.isDeviceLocked == false && (AgentClipboard.active ||
                it.getSystemService(AppOpsManager::class.java)?.checkOpNoThrow(
                    "android:read_clipboard", Process.myUid(), it.opPackageName) == AppOpsManager.MODE_ALLOWED)
        } catch (_: Exception) { false }
    }
    private fun ambiguousNull(a: Activity) = when {
        api34 -> try { VirtualDevices.ambiguous(a) } catch (_: Exception) { true }
        Build.VERSION.SDK_INT == Build.VERSION_CODES.TIRAMISU -> try {
            val d = a.window?.decorView?.display
            val id = runCatching { a.display?.displayId }.getOrNull() ?: d?.displayId
            id != Display.DEFAULT_DISPLAY || d?.let { it.displayId != Display.DEFAULT_DISPLAY } == true ||
                a.getSystemService(DisplayManager::class.java)?.displays?.any { it.displayId != Display.DEFAULT_DISPLAY } != false
        } catch (_: Exception) { true }
        else -> false
    }
    private fun sync(d: ClipDescription?) {
        val curr = ClipStamp.of(d)
        val prev = observed
        observed = curr
        if (prev == null) {
            if (changeGeneration < 0) changeGeneration = 0
            return
        }
        val same = prev.empty == curr.empty && prev.digest.contentEquals(curr.digest) &&
            (prev.status == curr.status ||
                prev.status == ClipDescription.CLASSIFICATION_NOT_COMPLETE && curr.status == ClipDescription.CLASSIFICATION_COMPLETE)
        if (!same) changeGeneration++
    }
    private fun deferEmpty(a: Activity, type: String?, key: Any, reply: (JSONObject) -> Unit) {
        if (pendingProbes() >= MAX_PENDING_PROBES)
            return reply(refused("NotReadableError", "too many pending clipboard probes"))
        val batch = emptyBatches.lastOrNull { it.epoch == fgEpoch && it.activity.get() === a }
            ?: EmptyBatch(WeakReference(a), fgEpoch).also(emptyBatches::add)
        val waiter = EmptyWait(key, type, reply)
        batch.waiters.add(waiter)
        check(pendingProbes() <= MAX_PENDING_PROBES)
        pending[key] = {
            batch.waiters.remove(waiter)
            if (batch.waiters.isEmpty()) emptyBatches.remove(batch)
            if (emptyBatches.isEmpty() && emptyFlushPosted) {
                emptyFlushPosted = false
                main.removeCallbacks(emptyFlush)
            }
        }
        if (!emptyFlushPosted) {
            emptyFlushPosted = true
            main.post(emptyFlush)
        }
    }
    private fun flushEmpty() {
        emptyFlushPosted = false
        val batches = emptyBatches.toList()
        emptyBatches.clear()
        for (batch in batches) {
            val active = batch.waiters.filter { pending.containsKey(it.key) }
            if (active.isEmpty()) continue
            val a = batch.activity.get()
            val valid = !destroyed && batch.epoch == fgEpoch && a != null && context.activity === a && focused(a) != null
            if (!valid) {
                for (w in active) {
                    if (pending.remove(w.key) != null && !destroyed) w.reply(denied())
                }
                continue
            }
            val track = active.any { it.type == null } || changeGeneration >= 0
            var failure: JSONObject? = null
            val description = try {
                watchFocus(a.window?.decorView)
                val d = clipboardManager(a).primaryClipDescription
                if (focused(a) == null || (d == null && ambiguousNull(a))) {
                    failure = denied(); null
                } else {
                    if (track) sync(d)
                    d
                }
            } catch (_: SecurityException) {
                failure = denied(); null
            } catch (_: RuntimeException) {
                failure = refused("NotReadableError", "could not probe the clipboard"); null
            }
            val token = changeGeneration.toString()
            for (w in active) {
                if (destroyed) return
                if (pending.remove(w.key) == null) continue
                val resp = when {
                    failure != null -> failure
                    w.type == null -> answer(token)
                    w.type == "text/plain" -> answer(offersText(description))
                    else -> answer(offersImage(description))
                }
                w.reply(resp)
            }
        }
    }
    private fun probe(name: String, args: JSONObject, request: Int?, reply: (JSONObject) -> Unit) {
        if (destroyed) return
        if (entering && focused(context.activity) != null) {
            settleEntry()
            if (destroyed) return
        }
        val a = focused(context.activity)
        if (a == null) {
            val raw = context.activity
            if (entering && context.foreground && raw != null && context.awaitingWindowFocus) {
                if (pendingProbes() >= MAX_PENDING_PROBES)
                    return reply(refused("NotReadableError", "too many pending clipboard probes"))
                armEntry(raw)
                val key = request ?: Any()
                val entry = HeldProbe(key, name, args, request, reply)
                heldEntry.add(entry)
                check(pendingProbes() <= MAX_PENDING_PROBES)
                pending[key] = { heldEntry.remove(entry) }
                return
            }
            return reply(denied())
        }
        val type = if (name != "has") null
            else args.opt("type") as? String ?: return reply(refused("TypeError", "has takes a MIME type string"))
        if (AgentClipboard.active) return reply(answer(when (type) {
            null -> AgentClipboard.changeCount.toString()
            "text/plain" -> AgentClipboard.text != null
            "image/png" -> AgentClipboard.image?.let(Files::regular) == true
            else -> false
        }))
        if (type != null && type != "text/plain" && type != "image/png") return reply(answer(false))
        val track = type == null || changeGeneration >= 0
        if (pendingProbes() >= MAX_PENDING_PROBES && emptyBatches.any { it.epoch == fgEpoch && it.activity.get() === a })
            return reply(refused("NotReadableError", "too many pending clipboard probes"))
        val answer = try {
            watchFocus(a.window?.decorView)
            val d = clipboardManager(a).primaryClipDescription
            if (focused(a) == null || (d == null && ambiguousNull(a))) denied() else if (d == null) null else {
                if (track) sync(d)
                answer(if (type == null) changeGeneration.toString() else if (type == "text/plain") offersText(d) else offersImage(d))
            }
        } catch (_: SecurityException) { denied() }
        catch (_: RuntimeException) { refused("NotReadableError", "could not probe the clipboard") }
        if (answer != null) return reply(answer)
        deferEmpty(a, type, request ?: Any(), reply)
    }
    private fun read(name: String, args: JSONObject, request: Int?, reply: (JSONObject) -> Unit) {
        if (name != "read" && name != "readText") return reply(JSONObject().put("error", "NotSupportedError"))
        val first = name == "readText"
        val want = if (first) ReadSelection(text = true, image = false)
            else readSelection(args) ?: return reply(refused("TypeError", "types must be a list of MIME type strings"))
        val activity = context.activity ?: return reply(denied())
        val view = activity.window.decorView
        if (!view.hasWindowFocus()) return reply(denied())
        if (AgentClipboard.active) {
            if (first) {
                val clip = AgentClipboard.text?.let { ClipData.newPlainText(null, it) }
                return reply(TextItems(clip, true).answer())
            }
            return reply(readAgentClipboard(want))
        }
        val clip = try {
            val board = activity.getSystemService(ClipboardManager::class.java)
            fun offered() = (want.text || want.image) && board.primaryClipDescription?.let { !first || offersText(it) } == true
            if (!offered()) null else board.primaryClip.also {
                if (it == null && offered()) return reply(denied())
            }
        } catch (_: SecurityException) {
            return reply(denied())
        } catch (_: RuntimeException) {
            return reply(refused("NotReadableError", "could not read the clipboard"))
        }
        if (!view.hasWindowFocus()) return reply(denied())
        if (clip == null) {
            // The clipboard service can see a focus loss before the UI thread receives it.
            main.post {
                val locked = activity.getSystemService(KeyguardManager::class.java).isDeviceLocked
                reply(if (view.hasWindowFocus() && !locked) TextItems(null, first).answer() else denied())
            }
            return
        }
        val complete: (JSONObject) -> Unit = {
            if (request != null) pending.remove(request)
            reply(it)
        }
        if (!first) {
            val read = ItemRead(context, view, clip, want, complete)
            if (request != null) pending[request] = read::cancel
            read.start()
            return
        }
        val items = TextItems(clip.takeIf { offersText(it.description) }, first)
        if (!items.needsProvider()) return reply(items.answer())
        val read = PendingRead(view, items, complete)
        if (request != null) pending[request] = read::cancel
        read.start(context.application)
    }

    private fun readAgentClipboard(want: ReadSelection): JSONObject {
        val text = if (want.text) AgentClipboard.text else null
        val image = if (want.image) AgentClipboard.image?.takeIf(Files::regular) else null
        if (text == null && image == null) return JSONObject().put("exact:answer", JSONArray())
        val record = JSONObject()
        if (text != null) {
            if (text.length > MAX_TEXT || text.toByteArray().size > MAX_TEXT) return tooLarge()
            record.put("text/plain", text)
        }
        if (image != null) {
            if (image.length() > MAX_IMAGE_BYTES) return refused("DataError", "image/png is over 64 MiB")
            val dir = context.temporary
            if (!dir.isDirectory && !dir.mkdirs() && !dir.isDirectory) {
                return refused("NotReadableError", "temporary storage unavailable")
            }
            val dest = File(dir, "clipboard-${UUID.randomUUID()}.png")
            try {
                image.inputStream().use { input -> Files.output(dest).use { output -> input.copyTo(output) } }
            } catch (_: IOException) {
                dest.delete()
                return refused("NotReadableError", "clipboard image unavailable")
            }
            record.put("image/png", "app:/tmp/${dest.name}")
        }
        return JSONObject().put("exact:answer", JSONArray().put(record))
    }
}

internal data class ReadSelection(val text: Boolean, val image: Boolean) {
    companion object {
        val ALL = ReadSelection(text = true, image = true)
    }
}

internal fun readSelection(args: JSONObject): ReadSelection? {
    if (!args.has("types")) return ReadSelection.ALL
    val raw = args.opt("types")
    if (raw !is JSONArray) return null
    var text = false
    var image = false
    for (i in 0 until raw.length()) {
        val value = raw.get(i) as? String ?: return null
        if (value == "text/plain") text = true
        else if (value == "image/png") image = true
    }
    return ReadSelection(text = text, image = image)
}

internal fun offersText(description: ClipDescription?) = description != null &&
        (description.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) ||
            description.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML) || description.hasMimeType("text/x-moz-url"))
internal fun offersImage(d: ClipDescription?) = d != null &&
    (d.hasMimeType("image/*") || (0 until d.mimeTypeCount).any { d.getMimeType(it).startsWith("image/") })

internal class TextItems(private val clip: ClipData?, private val first: Boolean) {
    private val count = clip?.itemCount ?: 0
    private val resolved = AtomicReferenceArray<String?>(count)

    fun needsProvider(): Boolean {
        for (i in 0 until count) {
            val item = clip!!.getItemAt(i)
            if (item.text != null) { if (first) return false }
            else if (item.uri?.scheme == ContentResolver.SCHEME_CONTENT) return true
        }
        return false
    }

    // At the deadline, keep inline strings and any provider text that finished in time, in clipboard order.
    fun answer(provider: ((Uri, Int, Boolean) -> String?)? = null): JSONObject {
        val records = JSONArray()
        var remaining = MAX_TEXT
        var unavailable: JSONObject? = null
        for (i in 0 until count) {
            val item = clip!!.getItemAt(i)
            val value = try {
                item.text?.toString() ?: resolved.get(i) ?: item.uri
                    ?.takeIf { it.scheme == ContentResolver.SCHEME_CONTENT }
                    ?.let { provider?.invoke(it, remaining, i == 0) }
            } catch (_: OverLimit) {
                return tooLarge()
            } catch (e: Exception) {
                unavailable = if (e is SecurityException) denied() else refused("NotReadableError", "could not read clipboard text")
                continue
            } ?: continue
            if (value.length > remaining) return tooLarge()
            remaining -= value.toByteArray().size
            if (remaining < 0) return tooLarge()
            if (item.text == null) resolved.set(i, value)
            if (first) return JSONObject().put("exact:answer", value)
            records.put(JSONObject().put("text/plain", value))
        }
        if (records.length() == 0 && unavailable != null) return unavailable
        return JSONObject().put("exact:answer", if (first) "" else records)
    }
}

internal fun View.watchFocus(onDetach: (() -> Unit)? = null, onGain: (() -> Unit)? = null, onLost: () -> Unit = {}): () -> Unit {
    val ref = WeakReference(this)
    val watcher = object : ViewTreeObserver.OnWindowFocusChangeListener, View.OnAttachStateChangeListener {
        fun stop() = ref.get()?.also { ref.clear() }?.let {
            if (it.viewTreeObserver.isAlive) it.viewTreeObserver.removeOnWindowFocusChangeListener(this)
            it.removeOnAttachStateChangeListener(this)
        } ?: Unit
        override fun onWindowFocusChanged(focused: Boolean) { if (focused) onGain?.invoke() else onLost() }
        override fun onViewDetachedFromWindow(v: View) = stop().also { (onDetach ?: onLost)() }
        override fun onViewAttachedToWindow(v: View) {}
    }
    return watcher.also { viewTreeObserver.addOnWindowFocusChangeListener(it); addOnAttachStateChangeListener(it) }::stop
}
private class PendingRead(
    private val view: View, private val items: TextItems, private val reply: (JSONObject) -> Unit,
) {
    private val signal = CancellationSignal()
    private val deadline = SystemClock.uptimeMillis() + PROVIDER_TIMEOUT_MS
    private val timeout = Runnable { finish(items.answer(), cancel = true) }
    private var unwatch: (() -> Unit)? = null
    private var done = false

    fun start(app: Context) {
        unwatch = view.watchFocus { finish(denied(), cancel = true) }
        main.postAtTime(timeout, deadline)
        try {
            readProviders(app, items, signal, deadline, WeakReference(this))
        } catch (busy: RejectedExecutionException) {
            finish(items.answer { _, _, _ -> throw busy })
        }
    }

    fun cancel() = finish(null, cancel = true)

    fun finish(answer: JSONObject?, cancel: Boolean = false) {
        if (done) return
        done = true
        main.removeCallbacks(timeout)
        unwatch?.invoke()
        if (cancel) signal.cancel()
        if (answer != null) reply(if (view.hasWindowFocus()) answer else denied())
    }
}

private fun readProviders(app: Context, items: TextItems, signal: CancellationSignal, deadline: Long, read: WeakReference<PendingRead>) {
    workers.execute {
        val result = items.answer { uri, remaining, primary ->
            signal.throwIfCanceled()
            if (SystemClock.uptimeMillis() >= deadline) null else try {
                uriText(app, uri, remaining, primary, signal, deadline)
            } catch (e: OperationCanceledException) {
                if (!signal.isCanceled && SystemClock.uptimeMillis() < deadline) throw e
                null
            }
        }
        main.post { read.get()?.finish(result) }
    }
}

internal fun checkTime(signal: CancellationSignal, deadline: Long) {
    signal.throwIfCanceled()
    if (SystemClock.uptimeMillis() >= deadline) throw OperationCanceledException()
}

internal fun readable(app: Context, uri: Uri, image: Boolean = false): Boolean {
    val authority = uri.authority?.substringAfterLast('@') ?: return false
    val owner = app.packageManager.resolveContentProvider(authority, 0)
    if (owner?.applicationInfo?.uid == Process.myUid()) {
        // ClipboardService verifies the copying app can grant each URI before accepting its clip.
        // Only the host's unexported Files provider serves our own pasted images; no other private provider is opened.
        return image && !owner.exported && owner.name == dev.exact.canvas.Files::class.java.name &&
            uri.authority == "${app.packageName}.exact.files" &&
            uri.pathSegments.firstOrNull() in setOf("app", "clipboard")
    }
    // A foreign clip must not borrow an unrelated read permission held by this app.
    val public = owner != null && owner.exported && owner.readPermission == null && owner.pathPermissions.isNullOrEmpty()
    return public || app.checkUriPermission(uri, Process.myPid(), Process.myUid(), Intent.FLAG_GRANT_READ_URI_PERMISSION) ==
        PackageManager.PERMISSION_GRANTED
}

internal fun uriText(app: Context, uri: Uri, remaining: Int, primary: Boolean, signal: CancellationSignal, deadline: Long): String? {
    if (!readable(app, uri)) return null
    val resolver = app.contentResolver
    checkTime(signal, deadline)
    val type = resolver.getType(uri)
    checkTime(signal, deadline)
    val format = when {
        type == "text/plain" -> "text/plain"
        !resolver.getStreamTypes(uri, "text/plain").isNullOrEmpty() -> "text/plain"
        // Android Chrome exposes the primary item’s coerced string through both plain-text reads.
        primary && type?.startsWith("text/") == true -> "text/*"
        else -> return null
    }
    checkTime(signal, deadline)
    return resolver.openTypedAssetFileDescriptor(uri, format, null, signal)?.use { descriptor ->
        val out = ByteArrayOutputStream()
        copyProvider(descriptor, out, remaining, signal, deadline) { throw OverLimit("text/plain is over 1 MiB") }
        out.toString("UTF-8")
    }
}

internal fun copyProvider(descriptor: AssetFileDescriptor, out: OutputStream, limit: Int,
                          signal: CancellationSignal, deadline: Long, tooLarge: () -> Nothing) {
    descriptor.createInputStream().use { stream ->
        val buffer = ByteArray(32 * 1024)
        val fd = descriptor.fileDescriptor
        // Another reader of a provider pipe can take the bytes between poll and read.
        val mode = Os.fstat(fd).st_mode
        if (OsConstants.S_ISFIFO(mode) || OsConstants.S_ISSOCK(mode)) {
            val flags = Os.fcntlInt(fd, OsConstants.F_GETFL, 0)
            Os.fcntlInt(fd, OsConstants.F_SETFL, flags or OsConstants.O_NONBLOCK)
        }
        val poll = arrayOf(StructPollfd().apply { this.fd = fd; events = OsConstants.POLLIN.toShort() })
        var remaining = limit
        while (true) {
            checkTime(signal, deadline)
            val left = deadline - SystemClock.uptimeMillis()
            if (left <= 0) throw OperationCanceledException()
            if (Os.poll(poll, minOf(left, 100).toInt()) == 0) continue
            checkTime(signal, deadline)
            val size = stream.read(buffer, 0, minOf(buffer.size, remaining + 1))
            if (size < 0) break
            if (size > remaining) tooLarge()
            out.write(buffer, 0, size)
            remaining -= size
        }
        checkTime(signal, deadline)
    }
}
