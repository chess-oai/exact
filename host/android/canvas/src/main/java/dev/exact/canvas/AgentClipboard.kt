package dev.exact.canvas

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Parcel
import android.text.NoCopySpan
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.SuggestionRangeSpan
import android.text.style.SuggestionSpan
import android.view.inputmethod.BaseInputConnection
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

/**
 * The Android session's clipboard state and cross-surface write order (LLP 1133.006 D2).
 *
 * Package writes, Contract `copyText`, hosted `FieldText` Copy/Cut, and painted `TextSelection` Copy
 * all take monotonic sequence tickets here so a later admitted write supersedes any earlier pending
 * write regardless of which surface started it. Under the agent (unbound), reads and writes share
 * this process's private clipboard instead of the system's.
 */
object AgentClipboard {
    /** Binder parcel bound shared with `ClipboardWrite.kt` (256 KiB). */
    private const val MOST_PARCEL = 256 * 1024

    val active: Boolean get() = agentCarried() && Native.underAgent("clipboard") && android.system.Os.getenv("EXACT_DEVICE") != "real"
    var text: String? = null
        private set
    var changeCount: Long = 0L
        private set
    /** Sanitized HTML a package write left beside [text]. */
    var html: String? = null
        private set
    /** Sanitized PNG a package write left in `cacheDir/exact.clipboard.session`. */
    var image: File? = null
        private set
    /** The full ClipData for agent-mode field Copy/Paste (preserving non-IME spans on paste). */
    internal var clip: ClipData? = null
        private set

    private val lock = Any()
    /** Latest admitted clipboard write ticket across all surfaces. */
    private var latestOrder = 0L
    /** Highest ticket that has actually written to the clipboard (or been noted as landed). */
    private var lastLanded = 0L
    /** Ticket of a promised JS package write currently awaiting its data, or 0 if none. */
    private var awaitingOrder = 0L
    private val listeners = CopyOnWriteArrayList<(Long) -> Unit>()

    /** Reserve the next write sequence ticket synchronously. When [waiting] is true, records an
     * awaiting promised package write so a later native copy/cut announces sequence advancement
     * to wake and abort it immediately even if its promise never settles (LLP 1133.006 D2). */
    fun beginWrite(waiting: Boolean = false, notify: Boolean = true): Long {
        val ticket: Long
        val wake: Boolean
        synchronized(lock) {
            ticket = ++latestOrder
            wake = notify && awaitingOrder != 0L
            awaitingOrder = if (waiting) ticket else 0L
        }
        for (listener in listeners) listener(ticket)
        if (wake) {
            try {
                Exact.changed("exact-sequence:clipboard:write:$ticket")
            } catch (_: UnsatisfiedLinkError) {
                // Unit tests without the native library loaded have no runner to wake.
            }
        }
        return ticket
    }

    /** Whether [ticket] is still the latest admitted clipboard write. */
    fun isCurrentWrite(ticket: Long): Boolean = synchronized(lock) { ticket > 0L && ticket == latestOrder }

    /** Register a listener notified off-lock whenever [beginWrite] advances the sequence. */
    fun addOrderListener(listener: (Long) -> Unit) { listeners.add(listener) }
    fun removeOrderListener(listener: (Long) -> Unit) { listeners.remove(listener) }

    /** Run [write] and record [ticket] as landed iff [ticket] is still the latest admitted write.
     * [write] returns true only when the clipboard write succeeded, so failed writes never advance
     * [lastLanded]. Returns true if published, false if superseded or if [write] returned false. */
    fun publish(ticket: Long, write: () -> Boolean): Boolean {
        synchronized(lock) {
            if (ticket <= 0L || ticket != latestOrder) return false
        }
        if (!write()) return false
        synchronized(lock) {
            if (ticket > lastLanded) lastLanded = ticket
        }
        return true
    }

    /** Record that a non-package native write (such as `EditText` Copy/Cut) with [ticket] landed. */
    internal fun noteLanded(ticket: Long) {
        if (ticket <= 0L) return
        synchronized(lock) {
            if (ticket > lastLanded) lastLanded = ticket
        }
    }

    /** Contract `copyText` or canvas `TextSelection` Copy. When [ticket] is 0 (legacy/direct callers),
     * reserves a fresh ticket first. Delayed copies with an earlier [ticket] never overwrite a newer
     * write that has already landed. */
    internal fun copy(context: Context, label: CharSequence?, value: String, ticket: Long = 0L): Boolean {
        val effective = if (ticket > 0L) ticket else beginWrite()
        synchronized(lock) {
            if (effective <= lastLanded) return false
        }
        if (active) {
            put(value, null, null, ClipData.newPlainText(label, value))
        } else {
            try {
                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(label, value))
            } catch (_: RuntimeException) {
                return false
            }
        }
        noteLanded(effective)
        return true
    }

    /** Strip IME-only and non-copyable spans from a copied field slice so agent-mode Copy/Paste
     * matches Android's `TextView` / `Parcel` clipboard behavior (expo/exact#1588). */
    internal fun stripCopySpans(source: CharSequence): CharSequence {
        if (source !is Spanned) return source.toString()
        val copy = SpannableStringBuilder(source)
        BaseInputConnection.removeComposingSpans(copy)
        for (span in copy.getSpans(0, copy.length, Any::class.java)) {
            val flags = copy.getSpanFlags(span)
            val isComposing = (flags and Spanned.SPAN_COMPOSING) != 0
            val isSuggestion = span is SuggestionSpan ||
                (Build.VERSION.SDK_INT >= 33 && span is SuggestionRangeSpan)
            if (isComposing || span is NoCopySpan || isSuggestion) {
                copy.removeSpan(span)
            }
        }
        return copy
    }

    /** Whether [slice] as a plain-text [ClipData] fits within Android's 256 KiB Binder parcel bound. */
    internal fun fitsBinderText(slice: CharSequence): Boolean {
        if (slice.length.toLong() * 2L > MOST_PARCEL) return false
        return fitsBinderParcel(ClipData.newPlainText(null, stripCopySpans(slice)))
    }

    /** Copy [slice] from a hosted `EditText` into the private agent clipboard after validating the
     * 256 KiB Binder parcel bound. Returns the write ticket if copied, or 0L if refused (without
     * reserving a ticket or superseding any pending write). */
    internal fun copyField(slice: CharSequence): Long {
        val cleaned = stripCopySpans(slice)
        val built = ClipData.newPlainText(null, cleaned)
        if (!fitsBinderParcel(built)) return 0L
        val ticket = beginWrite()
        put(cleaned.toString(), null, null, built)
        noteLanded(ticket)
        return ticket
    }

    private fun fitsBinderParcel(clip: ClipData): Boolean {
        val textLen = clip.getItemAt(0).text?.length ?: 0
        if (textLen.toLong() * 2L > MOST_PARCEL) return false
        val parcel = Parcel.obtain()
        return try {
            clip.writeToParcel(parcel, 0)
            parcel.dataSize() <= MOST_PARCEL
        } catch (_: RuntimeException) {
            false
        } finally {
            parcel.recycle()
        }
    }

    /** What a package write leaves on the session's clipboard, in place of what was there. */
    fun put(text: String?, html: String?, image: File? = null, rawClip: ClipData? = null) {
        val previous = this.image
        this.text = text
        this.html = html
        this.image = image
        this.clip = rawClip ?: when {
            html != null && text != null -> ClipData.newHtmlText(null, text, html)
            text != null -> ClipData.newPlainText(null, text)
            else -> null
        }
        if (previous != null && previous != image) previous.delete()
        changeCount++
    }

    internal fun clearAgentClip() {
        val previous = this.image
        this.text = null
        this.html = null
        this.image = null
        this.clip = null
        previous?.delete()
    }
}
