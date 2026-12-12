package exact.clipboard

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.os.Looper
import android.os.TransactionTooLargeException
import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.Cause
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.ExtensionInvokeTest.Host
import dev.exact.canvas.Extensions
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowClipboardManager
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** The Android writes (LLP 1133.006 D7, expo/exact#1588): what lands on the clip, and each refusal. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 34], manifest = Config.NONE, shadows = [Host::class, AndroidWriteTest.Board::class])
class AndroidWriteTest {
    /** The clipboard service, which a test can make refuse the next clip as Binder or the system would. */
    @Implements(ClipboardManager::class)
    class Board : ShadowClipboardManager() {
        companion object { var failure: RuntimeException? = null }
        @Implementation override fun setPrimaryClip(clip: ClipData) {
            failure?.let { failure = null; throw it }
            super.setPrimaryClip(clip)
        }
    }

    private val window = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = window.get()
    private val board = activity.getSystemService(ClipboardManager::class.java)
    private val module = ClipboardModule(ExtensionContext(activity.applicationContext, "clipboard"))
    private val label = activity.applicationInfo.loadLabel(activity.packageManager)

    init {
        Extensions.front = { activity }
        window.windowFocusChanged(true)
    }

    @After fun leave() {
        Extensions.front = { null }
        Board.failure = null
    }

    private fun call(name: String, args: JSONObject): JSONObject {
        var result: JSONObject? = null
        module.later(name, args) { result = it }
        return settle { result }
    }

    /** What [answer] holds once the worker's turn has come back to the main thread. */
    private fun <T> settle(answer: () -> T?): T {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (System.nanoTime() < end) {
            shadowOf(Looper.getMainLooper()).idle()
            answer()?.let { return it }
            Thread.sleep(5)
        }
        throw AssertionError("no answer")
    }

    /** A write sent as the runner sends it, numbered [request], answered into [answers]. */
    private fun send(request: Int, item: JSONObject, answers: MutableMap<Int, JSONObject>) =
        module.later("write", JSONObject().put("data", JSONArray().put(item)), null, Cause("app", request = request)) { answers[request] = it }

    /** The worker kept busy until the returned latch is counted down, so writes wait their turn. */
    private fun holdWorker(): CountDownLatch {
        val release = CountDownLatch(1)
        val started = CountDownLatch(1)
        writeWorker.execute { started.countDown(); release.await(10, TimeUnit.SECONDS) }
        started.await(10, TimeUnit.SECONDS)
        return release
    }

    private fun write(vararg items: JSONObject) = call("write", JSONObject().put("data", JSONArray(items.toList())))
    private fun writeText(text: Any) = call("writeText", JSONObject().put("data", text))
    private fun refusal(answer: JSONObject) = "${answer.optString("error")}: ${answer.optString("message")}"
    private fun clipText() = board.primaryClip?.getItemAt(0)?.text?.toString()

    @Test fun writeTextAndAPlainItemLandAsTheAppsLabelledPlainClip() {
        assertEquals("{}", writeText("Copied from the fixture").toString())
        assertEquals("Copied from the fixture", clipText())
        assertEquals(label.toString(), board.primaryClipDescription!!.label.toString())
        assertEquals(listOf("text/plain"), (0 until board.primaryClipDescription!!.mimeTypeCount).map(board.primaryClipDescription!!::getMimeType))
        assertEquals("{}", write(JSONObject().put("text/plain", "line\n\"🍋\"")).toString())
        assertEquals("line\n\"🍋\"", clipText())
        assertEquals("{}", writeText("").toString())
        assertEquals("", clipText())
    }

    @Test fun anEmptyWriteResolvesAndLeavesTheClipboard() {
        writeText("kept")
        assertEquals("{}", call("write", JSONObject().put("data", JSONArray())).toString())
        assertEquals("kept", clipText())
    }

    @Test fun eachShapeRefusalLeavesTheClipboard() {
        writeText("kept")
        assertEquals("TypeError: write takes a list of ClipboardItem", refusal(call("write", JSONObject().put("data", "text"))))
        assertEquals("TypeError: writeText takes a string", refusal(writeText(7)))
        assertEquals("NotAllowedError: Support for multiple ClipboardItems is not implemented.",
            refusal(write(JSONObject().put("text/plain", "a"), JSONObject().put("text/plain", "b"))))
        assertEquals("TypeError: a ClipboardItem has at least one type", refusal(write(JSONObject())))
        assertEquals("TypeError: text/plain is a string", refusal(write(JSONObject().put("text/plain", 7))))
        assertEquals("NotAllowedError: Type image/jpeg not supported on write.",
            refusal(write(JSONObject().put("text/plain", "a").put("image/jpeg", "app:/tmp/a.jpg"))))
        assertEquals("TypeError: text/html is a string", refusal(write(JSONObject().put("text/html", JSONObject()))))
        assertEquals("DataError: text/html is over 1 MiB", refusal(write(JSONObject().put("text/html", "é".repeat((1 shl 19) + 1)))))
        assertEquals("kept", clipText())
    }

    @Test fun theOneMiBCheckComesBeforeTheParcelBound() {
        assertEquals("DataError: text/plain is over 1 MiB", refusal(writeText("é".repeat((1 shl 19) + 1))))
        assertEquals("DataError: $OVER_PARCEL", refusal(writeText("é".repeat(1 shl 19))))
    }

    @Test fun textAtTheParcelBoundLandsAndOneUnitOverIsRefused() {
        // ASCII weighs two bytes a character (UTF-16), CJK three (UTF-8), an emoji four either way; ASCII after CJK adds
        // one byte, so the CJK text reaches the bound exactly.
        for ((unit, character) in listOf(2 to "a", 3 to "語", 4 to "🍋")) {
            var at = character.repeat(((MOST_PARCEL - parcelWeight(label)) / unit).toInt())
            while (parcelWeight(label) + parcelWeight(at + "a") <= MOST_PARCEL) at += "a"
            val over = at + "a"
            val weight = parcelWeight(label) + parcelWeight(at)
            assert(weight <= MOST_PARCEL && parcelWeight(label) + parcelWeight(over) > MOST_PARCEL)
            if (unit == 3) assertEquals(MOST_PARCEL.toLong(), weight)
            assertEquals("$character at the bound", "{}", writeText(at).toString())
            assertEquals(at, clipText())
            assertEquals("$character over the bound", "DataError: $OVER_PARCEL", refusal(writeText(over)))
            assertEquals(at, clipText())
        }
    }

    @Test fun parcelWeightIsTheLargerOfUtf8AndUtf16() {
        assertEquals(0L, parcelWeight(null))
        assertEquals(6L, parcelWeight("abc"))
        assertEquals(5L, parcelWeight("é語"))
        assertEquals(9L, parcelWeight("語語語"))
        assertEquals(4L, parcelWeight("🍋"))
        // A lone surrogate is U+FFFD as TextEncoder counts it: three bytes, against two for its one UTF-16 unit.
        assertEquals(3L, parcelWeight("\uD83C"))
        assertEquals(6L, parcelWeight("\uDF4B\uD83C"))
    }

    @Test fun theClipboardServicesRefusalsMapToDomErrors() {
        writeText("kept")
        Board.failure = RuntimeException(TransactionTooLargeException("data parcel size 1048808 bytes"))
        assertEquals("DataError: the clipboard item is too large for Binder", refusal(writeText("x")))
        Board.failure = SecurityException("not the owner")
        assertEquals("NotAllowedError: clipboard access was denied", refusal(writeText("x")))
        Board.failure = IllegalStateException("gone")
        assertEquals("UnknownError: could not write the clipboard item", refusal(writeText("x")))
        assertEquals("kept", clipText())
    }

    @Test fun aWriteNeedsNoFocus() {
        window.windowFocusChanged(false)
        Extensions.front = { null }
        assertEquals("{}", writeText("from the background").toString())
        assertEquals("from the background", clipText())
        assertNull(board.primaryClip?.getItemAt(0)?.htmlText)
    }

    private fun html() = board.primaryClip?.getItemAt(0)?.htmlText

    @Test fun htmlLandsSanitizedBesideTheItemsPlainText() {
        val item = JSONObject().put("text/plain", "Plain fallback")
            .put("text/html", "<p><b onclick=\"void 0\">Résumé</b> <a href=\"javascript:void(0)\">note</a><script>discard</script></p>")
        assertEquals("{}", write(item).toString())
        assertEquals("<p><b>Résumé</b> <a>note</a></p>", html())
        assertEquals("Plain fallback", clipText())
        // `newHtmlText` describes the clip as text/html; its item carries both.
        assertEquals(listOf("text/html"), (0 until board.primaryClipDescription!!.mimeTypeCount).map(board.primaryClipDescription!!::getMimeType))
    }

    @Test fun htmlAloneCarriesTheTextReadFromItAndReadTextAnswersThatText() {
        assertEquals("{}", write(JSONObject().put("text/html", "<h1>Title</h1><table><tr><td>a</td><td>b</td></tr></table>")).toString())
        assertEquals("Title\na\tb", clipText())
        assertEquals("Title\na\tb", call("readText", JSONObject()).getString("exact:answer"))
        // A hidden body sanitizes to nothing, which is written as Apple writes it.
        assertEquals("{}", write(JSONObject().put("text/html", "<html><body hidden><b>private draft</b></body></html>")).toString())
        assertEquals("", html())
        assertEquals("", clipText())
    }

    @Test fun htmlTheTokenizerCannotReadIsRefusedAndTheBoundsCountTheSanitizedHtml() {
        writeText("kept")
        assertEquals("NotAllowedError: could not sanitize text/html: </b> does not close the current element",
            refusal(write(JSONObject().put("text/html", "<b><p></b>x"))))
        // Escaping grows 220,000 ampersands past 1 MiB.
        assertEquals("DataError: sanitized text/html is over 1 MiB", refusal(write(JSONObject().put("text/html", "&".repeat(220_000)))))
        // Text and HTML share the bound: 70,000 characters of each weigh 280,000 bytes.
        assertEquals("DataError: $OVER_PARCEL",
            refusal(write(JSONObject().put("text/plain", "a".repeat(70_000)).put("text/html", "<b>${"a".repeat(69_993)}</b>"))))
        assertEquals("kept", clipText())
    }

    @Test fun onlyTheLatestWaitingWriteLandsAndTheOthersAbort() {
        val answers = mutableMapOf<Int, JSONObject>()
        val release = holdWorker()
        send(1, JSONObject().put("text/html", "<b>one</b>"), answers)
        send(2, JSONObject().put("text/html", "<b>two</b>"), answers)
        send(3, JSONObject().put("text/html", "<b>three</b>"), answers)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("AbortError: a later write superseded it", refusal(answers.getValue(1)))
        assertEquals("AbortError: a later write superseded it", refusal(answers.getValue(2)))
        release.countDown()
        assertEquals("{}", settle { answers[3] }.toString())
        assertEquals("<b>three</b>", html())
        // A plain-text write lands at once and supersedes HTML still waiting.
        val held = holdWorker()
        send(4, JSONObject().put("text/html", "<b>four</b>"), answers)
        send(5, JSONObject().put("text/plain", "five"), answers)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("AbortError: a later write superseded it", refusal(answers.getValue(4)))
        assertEquals("{}", answers.getValue(5).toString())
        held.countDown()
        settle { writeWorker.submit {}.get(); true }
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("five", clipText())
        assertNull(html())
    }

    @Test fun aCancelledWriteLandsNothing() {
        writeText("kept")
        val answers = mutableMapOf<Int, JSONObject>()
        val release = holdWorker()
        send(7, JSONObject().put("text/html", "<b>let go</b>"), answers)
        module.cancel(7)
        assertEquals("AbortError: the call was let go", refusal(answers.getValue(7)))
        release.countDown()
        writeWorker.submit {}.get(10, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("kept", clipText())
        assertTrue(answers.size == 1)
    }

    @Test fun aCopyTextMadeWhileAWriteWaitsIsNotOverwritten() {
        val answers = mutableMapOf<Int, JSONObject>()
        val release = holdWorker()
        send(8, JSONObject().put("text/html", "<b>earlier</b>"), answers)
        AgentClipboard.copy(activity, label, "copied later")
        release.countDown()
        assertEquals("AbortError: a later write superseded it", refusal(settle { answers[8] }))
        assertEquals("copied later", clipText())
    }

    @Test @Config(shadows = [Host::class, Board::class, AndroidProbeTest.AgentNative::class, AndroidProbeTest.AgentEnv::class])
    fun underTheAgentAWriteMovesTheChangeTokenAndACopyClearsItsHtml() {
        assertTrue(AgentClipboard.active)
        // A probe needs a resumed, focused, unlocked foreground, as AndroidProbeTest sets it up.
        Extensions.started()
        Extensions.resumed()
        Extensions.windowFocusChanged(true)
        shadowOf(activity.getSystemService(android.app.KeyguardManager::class.java)).setIsDeviceLocked(false)
        val probes = ClipboardModule(ExtensionContext(activity.applicationContext, "clipboard"))
        fun probe(name: String, args: JSONObject): JSONObject {
            var result: JSONObject? = null
            probes.later(name, args) { result = it }
            return settle { result }
        }
        fun token() = probe("changeCount", JSONObject()).getString("exact:answer")
        fun has(type: String) = probe("has", JSONObject().put("type", type)).getBoolean("exact:answer")
        try {
        val before = token()
        assertEquals("{}", write(JSONObject().put("text/html", "<b>bold</b>")).toString())
        val written = token()
        assertNotEquals(before, written)
        assertEquals("<b>bold</b>", AgentClipboard.html)
        // D6a: `has` answers only the types `read()` returns; the clip's plain text is one, its HTML is not.
        assertTrue(has("text/plain"))
        assertFalse(has("text/html"))
        // A refused write leaves the token as it was.
        assertEquals("NotAllowedError", write(JSONObject().put("image/jpeg", "app:/red.jpg")).getString("error"))
        assertEquals(written, token())
        // A write superseded by a later copy lands nothing: only the copy moves the token, and it clears the HTML.
        val answers = mutableMapOf<Int, JSONObject>()
        val release = holdWorker()
        send(9, JSONObject().put("text/html", "<b>earlier</b>"), answers)
        AgentClipboard.copy(activity, label, "copied")
        val copied = token()
        assertNotEquals(written, copied)
        assertNull(AgentClipboard.html)
        release.countDown()
        assertEquals("AbortError: a later write superseded it", refusal(settle { answers[9] }))
        assertEquals(copied, token())
        assertEquals("copied", AgentClipboard.text)
        } finally {
            probes.destroy {}
            Extensions.paused()
            Extensions.stopped(false)
        }
    }
}
