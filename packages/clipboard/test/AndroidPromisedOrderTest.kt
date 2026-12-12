package exact.clipboard

import android.app.Activity
import android.content.ClipboardManager
import android.graphics.Typeface
import android.os.Build
import android.os.Looper
import android.text.InputType
import android.text.NoCopySpan
import android.text.Spannable
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.method.PasswordTransformationMethod
import android.text.style.BackgroundColorSpan
import android.text.style.StyleSpan
import android.text.style.SuggestionRangeSpan
import android.text.style.SuggestionSpan
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.Cause
import dev.exact.canvas.ExactActivity
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.ExtensionInvokeTest.Host
import dev.exact.canvas.Extensions
import dev.exact.canvas.FieldText
import dev.exact.canvas.ModuleSession
import dev.exact.canvas.Requests
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Android promised-write and cross-surface write ordering (LLP 1133.006 D2, expo/exact#1588 part 2):
 * synchronous reservation, causal ordering across package writes / Contract `copyText` / `FieldText` Copy & Cut,
 * refused-action non-supersession, and IME span stripping on agent field Copy/Paste.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 34], manifest = Config.NONE, shadows = [Host::class])
class AndroidPromisedOrderTest {
    private val window = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = window.get()
    private val board = activity.getSystemService(ClipboardManager::class.java)
    private val module = ClipboardModule(ExtensionContext(activity.applicationContext, "clipboard"))
    private val label = activity.applicationInfo.loadLabel(activity.packageManager)

    init {
        Extensions.front = { activity }
        window.windowFocusChanged(true)
    }

    @After fun tearDown() {
        module.destroy {}
        AgentClipboard.clearAgentClip()
        Extensions.front = { null }
    }

    private fun <T> settle(answer: () -> T?): T {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (System.nanoTime() < end) {
            shadowOf(Looper.getMainLooper()).idle()
            answer()?.let { return it }
            Thread.sleep(5)
        }
        throw AssertionError("no answer")
    }

    private fun clipText() = board.primaryClip?.getItemAt(0)?.text?.toString()

    private fun holdWorker(): CountDownLatch {
        val release = CountDownLatch(1)
        val started = CountDownLatch(1)
        writeWorker.execute { started.countDown(); release.await(10, TimeUnit.SECONDS) }
        started.await(10, TimeUnit.SECONDS)
        return release
    }

    private fun encodeCopy(text: String, order: Long?): IntArray {
        val bytes = text.toByteArray(Charsets.UTF_8)
        val strWords = (bytes.size + 3) / 4
        val payloadWords = 1 + strWords + (if (order != null) 2 else 0)
        val out = IntArray(3 + payloadWords)
        out[0] = 3 // COPY
        out[1] = 1
        out[2] = payloadWords
        out[3] = bytes.size
        for (i in 0 until strWords) {
            var w = 0
            for (b in 0 until 4) {
                val idx = i * 4 + b
                if (idx < bytes.size) w = w or ((bytes[idx].toInt() and 0xff) shl (b * 8))
            }
            out[4 + i] = w
        }
        if (order != null) {
            out[4 + strWords] = order.toInt()
            out[5 + strWords] = (order ushr 32).toInt()
        }
        return out
    }

    @Test fun staleReservedTicketAbortsWithoutTouchingClipboard() {
        var settled: JSONObject? = null
        module.later("writeText", JSONObject().put("data", "initial")) { settled = it }
        assertEquals("{}", settle { settled }.toString())
        assertEquals("initial", clipText())

        val older = AgentClipboard.beginWrite(waiting = true, notify = false)
        val newer = AgentClipboard.beginWrite(waiting = false, notify = false)
        assertFalse(AgentClipboard.isCurrentWrite(older))
        assertTrue(AgentClipboard.isCurrentWrite(newer))

        var olderReply: JSONObject? = null
        module.later(
            "writeText",
            JSONObject().put("data", "stale").put("exact:clipboardOrder", older.toString()),
        ) { olderReply = it }
        assertEquals("AbortError", settle { olderReply }.optString("error"))
        assertEquals("initial", clipText())

        var newerReply: JSONObject? = null
        module.later(
            "writeText",
            JSONObject().put("data", "winner").put("exact:clipboardOrder", newer.toString()),
        ) { newerReply = it }
        assertEquals("{}", settle { newerReply }.toString())
        assertEquals("winner", clipText())
    }

    @Test fun nativeOrderAdvanceCancelsInFlightWorkerImmediately() {
        val release = holdWorker()
        val ticket = AgentClipboard.beginWrite(waiting = false, notify = false)
        var reply: JSONObject? = null
        module.later(
            "write",
            JSONObject()
                .put("data", JSONArray().put(JSONObject().put("text/html", "<b>slow</b>")))
                .put("exact:clipboardOrder", ticket.toString()),
            null,
            Cause("app", request = 42),
        ) { reply = it }

        // A later native copy advances the sequence before the worker finishes.
        val copyTicket = ModuleSession.beginClipboardWrite()
        assertTrue(copyTicket > ticket)
        assertTrue(AgentClipboard.copy(activity, label, "native-win", copyTicket))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("AbortError", settle { reply }.optString("error"))

        release.countDown()
        writeWorker.submit {}.get(10, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("native-win", clipText())
    }

    @Test fun delayedCopyWithEarlierTicketDoesNotClobberNewerLandedWrite() {
        // Simulates Contract `copyText` taking ticket 1 synchronously, then a newer package write
        // taking ticket 2 and landing before Android's UI thread drains `Request::Copy`.
        val copyTicket = ModuleSession.beginClipboardWrite()
        val writeTicket = AgentClipboard.beginWrite(waiting = false, notify = false)
        assertTrue(writeTicket > copyTicket)

        var reply: JSONObject? = null
        module.later(
            "writeText",
            JSONObject().put("data", "newer-package").put("exact:clipboardOrder", writeTicket.toString()),
        ) { reply = it }
        assertEquals("{}", settle { reply }.toString())
        assertEquals("newer-package", clipText())

        assertFalse(AgentClipboard.copy(activity, label, "older-copy", copyTicket))
        assertEquals("newer-package", clipText())
    }

    @Test fun delayedCopyWithEarlierTicketLandsWhenNewerPackageWriteFails() {
        val copyTicket = ModuleSession.beginClipboardWrite()
        val writeTicket = AgentClipboard.beginWrite(waiting = false, notify = false)

        // Delayed copy arrives while newer write has not landed yet.
        assertTrue(AgentClipboard.copy(activity, label, "preserved-copy", copyTicket))
        assertEquals("preserved-copy", clipText())

        // Newer write fails DataError (invalid PNG): preserved copy remains on clipboard.
        var reply: JSONObject? = null
        val badB64 = android.util.Base64.encodeToString("not a png".toByteArray(), android.util.Base64.NO_WRAP)
        module.later(
            "write",
            JSONObject()
                .put("data", JSONArray().put(JSONObject().put("image/png", JSONObject().put("base64", badB64))))
                .put("exact:clipboardOrder", writeTicket.toString()),
        ) { reply = it }
        assertEquals("DataError", settle { reply }.optString("error"))
        assertEquals("preserved-copy", clipText())
    }

    @Test fun requestsCopyWireFormatCarriesOrderAndKeepsLegacyCompat() {
        val exactActivity = Robolectric.buildActivity(ExactActivity::class.java).get()
        val requests = Requests(exactActivity)
        val exactBoard = exactActivity.getSystemService(ClipboardManager::class.java)

        val staleOrder = ModuleSession.beginClipboardWrite()
        val newerOrder = AgentClipboard.beginWrite(waiting = false, notify = false)
        assertTrue(AgentClipboard.copy(exactActivity, "App", "fresh", newerOrder))
        assertEquals("fresh", exactBoard.primaryClip?.getItemAt(0)?.text?.toString())

        // Encoded COPY carrying the stale order is dropped.
        requests.perform(encodeCopy("stale-from-wire", staleOrder), null)
        assertEquals("fresh", exactBoard.primaryClip?.getItemAt(0)?.text?.toString())

        // Legacy COPY without trailing order words still lands.
        requests.perform(encodeCopy("legacy-wire", null), null)
        assertEquals("legacy-wire", exactBoard.primaryClip?.getItemAt(0)?.text?.toString())
    }

    @Test fun fieldTextRefusedCopyAndCutDoNotSupersedePendingWrites() {
        val field = FieldText(activity)
        field.setText("secret text")
        field.requestFocus()

        // 1. Caret-only (empty selection): refused, does not advance order.
        field.setSelection(3, 3)
        val t1 = AgentClipboard.beginWrite(waiting = true, notify = false)
        assertFalse(field.onTextContextMenuItem(android.R.id.copy))
        assertFalse(field.onTextContextMenuItem(android.R.id.cut))
        assertTrue("empty selection must not supersede", AgentClipboard.isCurrentWrite(t1))

        // 2. Password field: refused, does not advance order or mutate text.
        field.setSelection(0, 6)
        field.transformationMethod = PasswordTransformationMethod.getInstance()
        assertFalse(field.onTextContextMenuItem(android.R.id.copy))
        assertFalse(field.onTextContextMenuItem(android.R.id.cut))
        assertTrue("password field must not supersede", AgentClipboard.isCurrentWrite(t1))
        assertEquals("secret text", field.text.toString())

        field.transformationMethod = null
        field.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        assertFalse(field.onTextContextMenuItem(android.R.id.copy))
        assertFalse(field.onTextContextMenuItem(android.R.id.cut))
        assertTrue("password inputType must not supersede", AgentClipboard.isCurrentWrite(t1))

        // 3. Read-only field: Cut refused (no advance, no mutation), Copy succeeds and supersedes.
        field.inputType = InputType.TYPE_CLASS_TEXT
        val savedKeyListener = field.keyListener
        field.keyListener = null
        field.setTextIsSelectable(true)
        field.setSelection(0, 6)
        assertFalse(field.onTextContextMenuItem(android.R.id.cut))
        assertTrue("read-only cut must not supersede", AgentClipboard.isCurrentWrite(t1))
        assertEquals("secret text", field.text.toString())
        assertTrue(field.onTextContextMenuItem(android.R.id.copy))
        assertFalse("valid read-only copy supersedes", AgentClipboard.isCurrentWrite(t1))
        assertEquals("secret", clipText())

        // 4. Oversized (> 256 KiB) Cut refused before taking ticket or mutating text.
        field.keyListener = savedKeyListener
        field.filters = emptyArray()
        val huge = "x".repeat(140_000)
        field.setText(huge)
        field.setSelection(0, huge.length)
        val t2 = AgentClipboard.beginWrite(waiting = true, notify = false)
        assertFalse(field.onTextContextMenuItem(android.R.id.cut))
        assertTrue("over-bound cut must not supersede", AgentClipboard.isCurrentWrite(t2))
        assertEquals(huge.length, field.text.length)

        // 5. Normal Cut succeeds, supersedes, and removes selection.
        field.setText("hello world")
        field.setSelection(0, 5)
        assertTrue(field.onTextContextMenuItem(android.R.id.cut))
        assertFalse("valid cut supersedes", AgentClipboard.isCurrentWrite(t2))
        assertEquals("hello", clipText())
        assertEquals(" world", field.text.toString())
    }

    @Test @Config(shadows = [Host::class, AndroidProbeTest.AgentNative::class, AndroidProbeTest.AgentEnv::class])
    fun agentFieldTextStripsImeSpansChecksBoundAndPastesFromSessionClipboard() {
        assertTrue(AgentClipboard.active)
        val source = FieldText(activity)
        val spanned = SpannableStringBuilder("hello world")
        spanned.setSpan(SuggestionSpan(Locale.US, arrayOf("helo"), SuggestionSpan.FLAG_EASY_CORRECT), 0, 5, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        spanned.setSpan(NoCopySpan.Concrete(), 0, 5, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        spanned.setSpan(BackgroundColorSpan(0x11223344), 6, 11, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE or Spanned.SPAN_COMPOSING)
        spanned.setSpan(StyleSpan(Typeface.BOLD), 0, 5, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        if (Build.VERSION.SDK_INT >= 33) {
            spanned.setSpan(SuggestionRangeSpan(), 0, 5, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        source.setText(spanned)
        source.requestFocus()
        source.setSelection(0, spanned.length)

        val pending = AgentClipboard.beginWrite(waiting = true, notify = false)
        assertTrue(source.onTextContextMenuItem(android.R.id.copy))
        assertFalse("agent copy supersedes pending write", AgentClipboard.isCurrentWrite(pending))
        assertEquals("hello world", AgentClipboard.text)

        // Paste into another field via accessibility ACTION_PASTE: IME/NoCopy spans are gone, bold remains.
        val dest = FieldText(activity)
        dest.requestFocus()
        @Suppress("DEPRECATION")
        val info = AccessibilityNodeInfo.obtain()
        dest.onInitializeAccessibilityNodeInfo(info)
        assertTrue(info.actionList.any { it.id == AccessibilityNodeInfo.ACTION_PASTE })
        assertTrue(dest.performAccessibilityAction(AccessibilityNodeInfo.ACTION_PASTE, null))
        assertEquals("hello world", dest.text.toString())
        val pastedSpanned = dest.text as Spanned
        val copiedSpanned = AgentClipboard.clip!!.getItemAt(0).text as Spanned
        assertEquals(0, copiedSpanned.getSpans(0, copiedSpanned.length, NoCopySpan::class.java).size)
        assertEquals(0, pastedSpanned.getSpans(0, pastedSpanned.length, SuggestionSpan::class.java).size)
        assertEquals(0, pastedSpanned.getSpans(0, pastedSpanned.length, NoCopySpan.Concrete::class.java).size)
        if (Build.VERSION.SDK_INT >= 33) {
            assertEquals(0, pastedSpanned.getSpans(0, pastedSpanned.length, SuggestionRangeSpan::class.java).size)
        }
        assertFalse(pastedSpanned.getSpans(0, pastedSpanned.length, Any::class.java).any {
            (pastedSpanned.getSpanFlags(it) and Spanned.SPAN_COMPOSING) != 0
        })
        assertTrue(pastedSpanned.getSpans(0, pastedSpanned.length, StyleSpan::class.java).isNotEmpty())

        // Ctrl+Shift+V pastes as plain text (no StyleSpan).
        val plain = FieldText(activity)
        plain.requestFocus()
        val shiftCtrlV = KeyEvent(0, 0, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_V, 0,
            KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON)
        assertTrue(plain.onKeyShortcut(KeyEvent.KEYCODE_V, shiftCtrlV))
        assertEquals("hello world", plain.text.toString())
        assertEquals(0, (plain.text as Spanned).getSpans(0, plain.text.length, StyleSpan::class.java).size)

        // Over-bound Cut in agent mode refuses without taking a ticket or mutating text.
        val huge = "a".repeat(140_000)
        source.setText(huge)
        source.setSelection(0, huge.length)
        val pending2 = AgentClipboard.beginWrite(waiting = true, notify = false)
        assertFalse(source.onTextContextMenuItem(android.R.id.cut))
        assertTrue("over-bound agent cut must not supersede", AgentClipboard.isCurrentWrite(pending2))
        assertEquals(huge.length, source.text.length)
        assertNotEquals(huge, AgentClipboard.text)
    }
}
