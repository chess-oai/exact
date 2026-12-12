package exact.clipboard

import android.app.Activity
import android.app.KeyguardManager
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.system.Os
import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.Cause
import dev.exact.canvas.ExtensionContext
import dev.exact.canvas.ExtensionInvokeTest.Host
import dev.exact.canvas.Extensions
import dev.exact.canvas.Native
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.RealObject
import org.robolectric.shadows.ShadowClipboardManager
import java.util.IdentityHashMap

@Implements(ClipboardManager::class)
internal class SpyClipboardManager : ShadowClipboardManager() {
    class BoardState {
        var clip: ClipData? = null
        var description: ClipDescription? = null
    }

    @field:RealObject private lateinit var realBoard: ClipboardManager

    companion object {
        var primaryClipReads = 0
        var textReads = 0
        var descriptionReads = 0
        var activeListeners = 0
        var registrations = 0
        var descriptionOverride: (() -> ClipDescription?)? = null
        val routed = IdentityHashMap<ClipboardManager, () -> BoardState>()
        private var routedStamp = 10_000L

        fun reset() {
            primaryClipReads = 0
            textReads = 0
            descriptionReads = 0
            activeListeners = 0
            registrations = 0
            descriptionOverride = null
            routed.clear()
            routedStamp = 10_000L
        }
    }

    private fun state(): BoardState? = routed[realBoard]?.invoke()

    @Implementation override fun getPrimaryClip(): ClipData? {
        primaryClipReads++
        return state()?.clip ?: super.getPrimaryClip()
    }

    @Implementation fun getText(): CharSequence? {
        textReads++
        return getPrimaryClip()?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text
    }

    @Implementation override fun getPrimaryClipDescription(): ClipDescription? {
        descriptionReads++
        descriptionOverride?.let { return it() }
        state()?.let { return it.description ?: it.clip?.description }
        return super.getPrimaryClipDescription()
    }

    @Implementation override fun setPrimaryClip(clip: ClipData?) {
        state()?.let { state ->
            state.clip = clip
            state.description = clip?.description?.let { d ->
                StampedDescription(
                    ++routedStamp,
                    *Array(d.mimeTypeCount) { d.getMimeType(it) },
                    label = d.label,
                    extras = d.extras,
                )
            }
            return
        }
        super.setPrimaryClip(clip)
    }

    @Implementation override fun clearPrimaryClip() {
        state()?.let { state ->
            state.clip = null
            state.description = null
            return
        }
        super.clearPrimaryClip()
    }

    @Implementation override fun addPrimaryClipChangedListener(listener: ClipboardManager.OnPrimaryClipChangedListener?) {
        activeListeners++
        registrations++
        super.addPrimaryClipChangedListener(listener)
    }

    @Implementation override fun removePrimaryClipChangedListener(listener: ClipboardManager.OnPrimaryClipChangedListener?) {
        if (activeListeners > 0) activeListeners--
        super.removePrimaryClipChangedListener(listener)
    }
}

internal class StampedDescription(
    private val stamped: Long,
    vararg mimes: String,
    private val classification: Int = ClipDescription.CLASSIFICATION_NOT_PERFORMED,
    label: CharSequence? = "fixture",
    private val styled: Boolean = false,
    extras: PersistableBundle? = null,
) : ClipDescription(label, mimes) {
    init {
        if (extras != null) setExtras(extras)
    }
    override fun getTimestamp(): Long = stamped
    override fun getClassificationStatus(): Int = classification
    override fun isStyledText(): Boolean = styled
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], manifest = Config.NONE, shadows = [Host::class, SpyClipboardManager::class])
class AndroidProbeTest {

    @Implements(Native::class, isInAndroidSdk = false)
    class AgentNative {
        companion object {
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun underAgent(name: String) = name == "clipboard"
        }
    }

    @Implements(Os::class)
    class AgentEnv {
        companion object {
            @JvmStatic @Implementation fun getenv(name: String): String? = when (name) {
                "EXACT_AGENT" -> "1"
                "EXACT_DEVICE" -> null
                else -> null
            }
        }
    }

    private val window = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = window.get()
    private val board = activity.getSystemService(ClipboardManager::class.java)
    private val extContext = ExtensionContext(activity.applicationContext, "clipboard")
    private lateinit var module: ClipboardModule

    @Before fun enter() {
        SpyClipboardManager.reset()
        Extensions.front = { activity }
        Extensions.started()
        Extensions.resumed()
        window.windowFocusChanged(true)
        Extensions.windowFocusChanged(true)
        shadowOf(activity.getSystemService(KeyguardManager::class.java)).setIsDeviceLocked(false)
        module = ClipboardModule(extContext)
    }

    @After fun leave() {
        module.destroy {}
        SpyClipboardManager.reset()
        Extensions.paused()
        Extensions.stopped(false)
        Extensions.front = { null }
    }

    private fun call(name: String, args: JSONObject = JSONObject()): JSONObject {
        lateinit var result: JSONObject
        module.later(name, args) { result = it }
        shadowOf(Looper.getMainLooper()).idle()
        return result
    }

    private fun has(type: Any?): JSONObject {
        val args = JSONObject()
        if (type != null) args.put("type", type)
        return call("has", args)
    }

    @Test fun hasChecksAdvertisedMimeTypesAndRejectsNonStringTypeWithoutReadingClipOrRegisteringListener() {
        board.clearPrimaryClip()
        assertFalse(has("text/plain").getBoolean("exact:answer"))
        assertFalse(has("image/png").getBoolean("exact:answer"))
        assertFalse(has("text/html").getBoolean("exact:answer"))
        assertFalse(has("application/pdf").getBoolean("exact:answer"))
        assertFalse(has("").getBoolean("exact:answer"))

        for (bad in listOf(null, JSONObject.NULL, 42, true)) {
            val error = has(bad)
            assertEquals("TypeError", error.getString("error"))
            assertEquals("has takes a MIME type string", error.getString("message"))
        }

        board.setPrimaryClip(ClipData.newPlainText(null, "hello"))
        assertTrue(has("text/plain").getBoolean("exact:answer"))
        assertFalse(has("image/png").getBoolean("exact:answer"))
        assertFalse(has("text/html").getBoolean("exact:answer"))

        board.setPrimaryClip(ClipData.newHtmlText(null, "hi", "<b>hi</b>"))
        assertTrue(has("text/plain").getBoolean("exact:answer"))
        assertFalse(has("text/html").getBoolean("exact:answer"))

        for (mime in listOf("image/png", "image/jpeg", "image/*")) {
            board.setPrimaryClip(ClipData(null, arrayOf(mime), ClipData.Item(Uri.parse("content://picture/1"))))
            assertTrue(mime, has("image/png").getBoolean("exact:answer"))
            assertFalse(mime, has("text/plain").getBoolean("exact:answer"))
        }

        board.setPrimaryClip(ClipData(null, arrayOf("image/png", "text/plain"), ClipData.Item("caption", null, Uri.parse("content://picture/2"))))
        assertTrue(has("image/png").getBoolean("exact:answer"))
        assertTrue(has("text/plain").getBoolean("exact:answer"))

        assertEquals(0, SpyClipboardManager.primaryClipReads)
        assertEquals(0, SpyClipboardManager.textReads)
        assertEquals(0, SpyClipboardManager.registrations)
        assertEquals(0, SpyClipboardManager.activeListeners)
    }

    @Test fun changeCountDerivesTokensFromDescriptionMetadataWithoutListenerOrClipReads() {
        var stamped = 1000L
        var mimes = arrayOf("text/plain")
        var label: CharSequence? = "first"
        var styled = false
        var extras: PersistableBundle? = null
        SpyClipboardManager.descriptionOverride = {
            StampedDescription(stamped, *mimes, label = label, styled = styled, extras = extras)
        }

        val t0 = call("changeCount").getString("exact:answer")
        assertTrue(t0.isNotEmpty())
        assertEquals(t0, call("changeCount").getString("exact:answer"))

        // Same millisecond with identical metadata keeps the token.
        assertEquals(t0, call("changeCount").getString("exact:answer"))

        // Same millisecond with different MIME type advances.
        mimes = arrayOf("image/png")
        val tMime = call("changeCount").getString("exact:answer")
        assertNotEquals(t0, tMime)
        assertEquals(tMime, call("changeCount").getString("exact:answer"))

        // Same millisecond and MIME type with different label advances.
        label = "screenshot"
        val tLabel = call("changeCount").getString("exact:answer")
        assertNotEquals(tMime, tLabel)

        // Same millisecond, MIME and label with different styled-text flag advances.
        styled = true
        val tStyled = call("changeCount").getString("exact:answer")
        assertNotEquals(tLabel, tStyled)

        // Empty PersistableBundle matches null extras; adding extras advances.
        extras = PersistableBundle()
        assertEquals(tStyled, call("changeCount").getString("exact:answer"))

        extras = PersistableBundle().apply {
            putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            putInt("count", 2)
            putStringArray("tags", arrayOf("a", "b"))
            putPersistableBundle("nested", PersistableBundle().apply { putLong("id", 7L) })
        }
        val tExtras = call("changeCount").getString("exact:answer")
        assertNotEquals(tStyled, tExtras)

        // Key insertion order inside PersistableBundle does not spuriously bump the token.
        extras = PersistableBundle().apply {
            putPersistableBundle("nested", PersistableBundle().apply { putLong("id", 7L) })
            putStringArray("tags", arrayOf("a", "b"))
            putInt("count", 2)
            putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
        }
        assertEquals(tExtras, call("changeCount").getString("exact:answer"))

        // Changing a nested extra value at the same millisecond advances.
        extras = PersistableBundle().apply {
            putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            putInt("count", 2)
            putStringArray("tags", arrayOf("a", "b"))
            putPersistableBundle("nested", PersistableBundle().apply { putLong("id", 8L) })
        }
        val tNested = call("changeCount").getString("exact:answer")
        assertNotEquals(tExtras, tNested)

        // Deeply nested and oversized extras terminate cleanly within the traversal bounds.
        var deep = PersistableBundle().apply { putInt("leaf", 1) }
        for (level in 0..12) {
            val parent = PersistableBundle()
            parent.putPersistableBundle("d$level", deep)
            deep = parent
        }
        deep.putIntArray("big", IntArray(400) { it })
        extras = deep
        val tBounded = call("changeCount").getString("exact:answer")
        assertNotEquals(tNested, tBounded)
        assertEquals(tBounded, call("changeCount").getString("exact:answer"))

        // Background copy changes timestamp and advances on return.
        window.windowFocusChanged(false)
        stamped = 2000L
        extras = null
        window.windowFocusChanged(true)
        val tBg = call("changeCount").getString("exact:answer")
        assertNotEquals(tBounded, tBg)

        // Clearing advances; repeated empty reads keep the token.
        SpyClipboardManager.descriptionOverride = { null }
        val tCleared = call("changeCount").getString("exact:answer")
        assertNotEquals(tBg, tCleared)
        assertEquals(tCleared, call("changeCount").getString("exact:answer"))

        // Calling has() after changeCount() observes an intermediate clip so a later clear advances.
        SpyClipboardManager.descriptionOverride = { StampedDescription(3000L, "image/png") }
        assertTrue(has("image/png").getBoolean("exact:answer"))
        SpyClipboardManager.descriptionOverride = { null }
        val tAfterHasClear = call("changeCount").getString("exact:answer")
        assertNotEquals(tCleared, tAfterHasClear)
        assertEquals(tAfterHasClear, call("changeCount").getString("exact:answer"))

        assertEquals(0, SpyClipboardManager.primaryClipReads)
        assertEquals(0, SpyClipboardManager.textReads)
        assertEquals(0, SpyClipboardManager.registrations)
        assertEquals(0, SpyClipboardManager.activeListeners)
    }

    @Test
    @Config(sdk = [35])
    fun probesRegisterZeroListenersAndReadZeroClipItemsOnApi35() {
        var stamped = 1000L
        var extras: PersistableBundle? = null
        SpyClipboardManager.descriptionOverride = { StampedDescription(stamped, "text/plain", extras = extras) }

        assertTrue(has("text/plain").getBoolean("exact:answer"))
        val t0 = call("changeCount").getString("exact:answer")
        assertEquals(t0, call("changeCount").getString("exact:answer"))

        extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        val t1 = call("changeCount").getString("exact:answer")
        assertNotEquals(t0, t1)

        stamped = 2000L
        extras = null
        assertNotEquals(t1, call("changeCount").getString("exact:answer"))

        // Zero OnPrimaryClipChangedListener registrations preserves the zero-AppOp guarantee
        // across all Android versions including Android 16 (API 36), where
        // ClipboardService.sendClipChangedBroadcast() notes READ_CLIPBOARD before callback delivery.
        assertEquals(0, SpyClipboardManager.registrations)
        assertEquals(0, SpyClipboardManager.activeListeners)
        assertEquals(0, SpyClipboardManager.primaryClipReads)
        assertEquals(0, SpyClipboardManager.textReads)
    }

    @Test fun changeCountIgnoresTextClassificationCompletionWithoutHidingSameMsCopy() {
        SpyClipboardManager.descriptionOverride = { null }
        val t0 = call("changeCount").getString("exact:answer")

        var stamped = 1000L
        var classification = ClipDescription.CLASSIFICATION_NOT_COMPLETE
        SpyClipboardManager.descriptionOverride = {
            StampedDescription(stamped, "text/plain", classification = classification)
        }
        val t1 = call("changeCount").getString("exact:answer")
        assertNotEquals(t0, t1)

        // Android text classification finishing for the same clip keeps the token.
        classification = ClipDescription.CLASSIFICATION_COMPLETE
        assertEquals(t1, call("changeCount").getString("exact:answer"))

        // A genuinely new copy in the same millisecond resets classification to NOT_COMPLETE and advances.
        classification = ClipDescription.CLASSIFICATION_NOT_COMPLETE
        val t2 = call("changeCount").getString("exact:answer")
        assertNotEquals(t1, t2)
        classification = ClipDescription.CLASSIFICATION_COMPLETE
        assertEquals(t2, call("changeCount").getString("exact:answer"))

        // Classification completing while unfocused keeps the token on return.
        stamped = 2000L
        classification = ClipDescription.CLASSIFICATION_NOT_COMPLETE
        val t3 = call("changeCount").getString("exact:answer")
        assertNotEquals(t2, t3)
        window.windowFocusChanged(false)
        classification = ClipDescription.CLASSIFICATION_COMPLETE
        window.windowFocusChanged(true)
        assertEquals(t3, call("changeCount").getString("exact:answer"))

        // Empty text (NOT_PERFORMED) followed by classifiable text (NOT_COMPLETE) at same ms advances.
        stamped = 3000L
        classification = ClipDescription.CLASSIFICATION_NOT_PERFORMED
        val tEmptyText = call("changeCount").getString("exact:answer")
        assertNotEquals(t3, tEmptyText)
        classification = ClipDescription.CLASSIFICATION_NOT_COMPLETE
        val tClassifiable = call("changeCount").getString("exact:answer")
        assertNotEquals(tEmptyText, tClassifiable)
        classification = ClipDescription.CLASSIFICATION_COMPLETE
        assertEquals(tClassifiable, call("changeCount").getString("exact:answer"))

        assertEquals(0, SpyClipboardManager.primaryClipReads)
        assertEquals(0, SpyClipboardManager.registrations)
    }

    @Test fun unfocusedLockedMissingActivityServiceErrorsAndDeferredRacesAreHandled() {
        board.setPrimaryClip(ClipData.newPlainText(null, "secret"))

        window.windowFocusChanged(false)
        assertEquals("NotAllowedError", has("text/plain").getString("error"))
        assertEquals("NotAllowedError", call("changeCount").getString("error"))
        assertEquals(0, SpyClipboardManager.descriptionReads)

        window.windowFocusChanged(true)
        shadowOf(activity.getSystemService(KeyguardManager::class.java)).setIsDeviceLocked(true)
        assertEquals("NotAllowedError", has("text/plain").getString("error"))
        assertEquals("NotAllowedError", call("changeCount").getString("error"))
        assertEquals(0, SpyClipboardManager.descriptionReads)

        shadowOf(activity.getSystemService(KeyguardManager::class.java)).setIsDeviceLocked(false)
        Extensions.front = { null }
        assertEquals("NotAllowedError", has("text/plain").getString("error"))
        assertEquals("NotAllowedError", call("changeCount").getString("error"))
        Extensions.front = { activity }

        // Losing focus while an empty clipboard is being confirmed refuses without advancing.
        board.setPrimaryClip(ClipData.newPlainText(null, "stable"))
        val beforeLostFocus = call("changeCount").getString("exact:answer")
        SpyClipboardManager.descriptionOverride = { null }
        val replies = mutableListOf<JSONObject>()
        Handler(Looper.getMainLooper()).post {
            assertTrue(activity.hasWindowFocus())
            module.later("has", JSONObject().put("type", "text/plain"), replies::add)
            module.later("changeCount", JSONObject(), replies::add)
        }
        window.windowFocusChanged(false)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(2, replies.size)
        assertEquals("NotAllowedError", replies[0].getString("error"))
        assertEquals("NotAllowedError", replies[1].getString("error"))

        SpyClipboardManager.descriptionOverride = null
        window.windowFocusChanged(true)
        assertEquals(beforeLostFocus, call("changeCount").getString("exact:answer"))

        SpyClipboardManager.descriptionOverride = { throw SecurityException("denied") }
        assertEquals("NotAllowedError", has("text/plain").getString("error"))
        assertEquals("NotAllowedError", call("changeCount").getString("error"))

        SpyClipboardManager.descriptionOverride = { throw RuntimeException("binder failed") }
        assertEquals("NotReadableError", has("text/plain").getString("error"))
        assertEquals("NotReadableError", call("changeCount").getString("error"))

        // An older deferred empty probe must not overwrite a newer clip copied before flush.
        val fresh = ClipboardModule(ExtensionContext(activity.applicationContext, "clipboard"))
        try {
            SpyClipboardManager.descriptionOverride = { null }
            var emptyFirst: JSONObject? = null
            var pngSecond: JSONObject? = null
            fresh.later("changeCount", JSONObject()) { emptyFirst = it }
            SpyClipboardManager.descriptionOverride = { StampedDescription(7000L, "image/png") }
            fresh.later("changeCount", JSONObject()) { pngSecond = it }
            shadowOf(Looper.getMainLooper()).idle()
            var pngThird: JSONObject? = null
            fresh.later("changeCount", JSONObject()) { pngThird = it }
            shadowOf(Looper.getMainLooper()).idle()
            val secondToken = pngSecond!!.getString("exact:answer")
            assertEquals(secondToken, emptyFirst!!.getString("exact:answer"))
            assertEquals(secondToken, pngThird!!.getString("exact:answer"))
        } finally {
            fresh.destroy {}
        }

        assertEquals(0, SpyClipboardManager.primaryClipReads)
        assertEquals(0, SpyClipboardManager.registrations)
    }

    @Test fun cancelAndDestroyBeforeDeferredEmptyProbeLeakNoReadOrReply() {
        board.clearPrimaryClip()
        val canceled = mutableListOf<JSONObject>()
        module.later("changeCount", JSONObject(), null, Cause("app", request = 7), canceled::add)
        val readsBeforeCancel = SpyClipboardManager.descriptionReads
        module.cancel(7)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(canceled.isEmpty())
        assertEquals(readsBeforeCancel, SpyClipboardManager.descriptionReads)

        val replies = mutableListOf<JSONObject>()
        module.later("changeCount", JSONObject(), replies::add)
        module.later("has", JSONObject().put("type", "text/plain"), replies::add)
        assertTrue(replies.isEmpty())

        var done = false
        module.destroy { done = true }
        assertTrue(done)
        val readsAtDestroy = SpyClipboardManager.descriptionReads

        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(replies.isEmpty())
        assertEquals(readsAtDestroy, SpyClipboardManager.descriptionReads)

        module.later("changeCount", JSONObject(), replies::add)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(replies.isEmpty())
        assertEquals(0, SpyClipboardManager.registrations)
    }

    @Test
    @Config(shadows = [AgentNative::class, AgentEnv::class, SpyClipboardManager::class])
    fun agentClipboardProbesSessionStateWithoutTouchingOsClipboard() {
        assertTrue(AgentClipboard.active)
        board.setPrimaryClip(ClipData(null, arrayOf("image/png"), ClipData.Item(Uri.parse("content://os/1"))))
        SpyClipboardManager.reset()

        assertFalse(has("text/plain").getBoolean("exact:answer"))
        assertFalse(has("image/png").getBoolean("exact:answer"))
        assertFalse(has("text/html").getBoolean("exact:answer"))
        assertEquals("TypeError", has(123).getString("error"))

        val c0 = call("changeCount").getString("exact:answer")
        assertEquals(c0, call("changeCount").getString("exact:answer"))

        AgentClipboard.copy(activity, "App", "first")
        assertTrue(has("text/plain").getBoolean("exact:answer"))
        assertFalse(has("image/png").getBoolean("exact:answer"))
        val c1 = call("changeCount").getString("exact:answer")
        assertNotEquals(c0, c1)

        AgentClipboard.copy(activity, "App", "second")
        val c2 = call("changeCount").getString("exact:answer")
        assertNotEquals(c1, c2)
        assertEquals("[]", call("read", JSONObject().put("types", JSONArray().put("image/png"))).getJSONArray("exact:answer").toString())
        assertEquals("second", call("read", JSONObject().put("types", JSONArray().put("text/plain"))).getJSONArray("exact:answer").getJSONObject(0).getString("text/plain"))
        assertEquals("[]", call("read", JSONObject().put("types", JSONArray())).getJSONArray("exact:answer").toString())

        window.windowFocusChanged(false)
        assertEquals("NotAllowedError", has("text/plain").getString("error"))
        assertEquals("NotAllowedError", call("changeCount").getString("error"))

        assertEquals(0, SpyClipboardManager.descriptionReads)
        assertEquals(0, SpyClipboardManager.primaryClipReads)
        assertEquals(0, SpyClipboardManager.registrations)
        assertEquals(0, SpyClipboardManager.activeListeners)
    }
}
