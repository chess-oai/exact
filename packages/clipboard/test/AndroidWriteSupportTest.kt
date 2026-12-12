package exact.clipboard

import dev.exact.canvas.AgentClipboard
import dev.exact.canvas.ExtensionInvokeTest.Host
import dev.exact.canvas.Extensions
import dev.exact.canvas.ModuleSession
import dev.exact.canvas.SynchronousExtension
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File

/**
 * The `writeSupport` precondition's Android answer (expo/exact#1588 part 1): a development bake serving several hosts
 * asks `writeSupportSync` when `write` is called, and on Android the clipboard's reader answers it on the calling
 * thread, with no module made. Its types are the declaration's own: the record keys whose `targets` admit Android,
 * which the substitute's Android answer repeats for the agent route.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 34], manifest = Config.NONE, shadows = [Host::class])
class AndroidWriteSupportTest {
    private val declaration = JSONObject(File("../../../packages/clipboard/exact.json").readText())
    private val body = """{"extension":"clipboard","sync":"writeSupportSync","args":{}}"""

    private fun strings(a: JSONArray) = (0 until a.length()).map { a.getString(it) }

    /** The record keys whose `targets` admit Android, in declaration order. */
    private fun declaredForAndroid(): List<String> {
        val record = declaration.getJSONObject("shapes").getJSONObject("ClipboardItem").getJSONObject("record")
        return record.keys().asSequence().filter { k ->
            val targets = record.getJSONObject(k).optJSONArray("targets")
            targets == null || strings(targets).contains("android")
        }.toList()
    }

    @Test fun theReaderAnswersTheDeclaredAndroidTypesAndPromisedData() {
        val answer = ClipboardModule.read(RuntimeEnvironment.getApplication(), JSONObject(body))!!
        assertEquals(declaredForAndroid(), strings(answer.getJSONArray("types")))
        assertEquals(WRITE_TYPES, strings(answer.getJSONArray("types")))
        assertEquals(true, answer.getBoolean("promised"))
        // The agent route reads the substitute: it must say the same.
        val source = (0 until declaration.getJSONArray("names").length()).map { declaration.getJSONArray("names").getJSONObject(it) }
            .single { it.optString("source") == "writeSupport" }
        assertEquals(answer.toString(), source.getJSONObject("substitute").getJSONObject("targets").getJSONObject("android").toString())
        // Another form, or another owner's, is not this reader's.
        assertNull(ClipboardModule.read(RuntimeEnvironment.getApplication(), JSONObject("""{"extension":"clipboard","sync":"other"}""")))
        assertNull(ClipboardModule.read(RuntimeEnvironment.getApplication(), JSONObject(body).put("owner", "other")))
    }

    @Test fun writeOrderReservesMonotonicTicketsAndChecksCurrent() {
        val app = RuntimeEnvironment.getApplication()
        val first = ClipboardModule.read(app, JSONObject("""{"extension":"clipboard","sync":"writeOrder","args":{"waiting":true,"paths":[]}}"""))!!
        val t1 = first.getString("order").toLong()
        assertTrue(t1 > 0L)
        assertTrue(ClipboardModule.read(app, JSONObject("""{"extension":"clipboard","sync":"writeOrder","args":{"order":"$t1"}}"""))!!.getBoolean("current"))
        val t2 = ModuleSession.beginClipboardWrite()
        assertTrue(t2 > t1)
        assertFalse(ClipboardModule.read(app, JSONObject("""{"extension":"clipboard","sync":"writeOrder","args":{"order":"$t1"}}"""))!!.getBoolean("current"))
        assertTrue(AgentClipboard.isCurrentWrite(t2))
    }

    @Test fun theHostsSynchronousCallReachesTheReaderWithNoModule() {
        exact.app.ExactExtensions.process(mapOf("clipboard" to SynchronousExtension(ClipboardModule::read) { error("a read makes no module") }))
        val app = RuntimeEnvironment.getApplication() as android.app.Application
        Extensions.bind(app)
        try {
            assertEquals("=" + ClipboardModule.writeSupport(), ModuleSession.sync(body))
        } finally {
            exact.app.ExactExtensions.process()
        }
    }
}
