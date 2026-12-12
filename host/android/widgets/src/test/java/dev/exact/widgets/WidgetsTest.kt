package dev.exact.widgets

import android.content.Context
import java.io.File
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], manifest = Config.NONE)
class WidgetsTest {
    private val context: Context = RuntimeEnvironment.getApplication()
    private val storeDir = File(context.noBackupFilesDir, "exact-widgets")

    @After
    fun tearDown() {
        storeDir.deleteRecursively()
        File(context.filesDir, "data/widget-store-generation").delete()
    }

    private fun writeStoreRevision(value: String?) {
        val file = File(context.filesDir, "data/widget-store-generation")
        if (value == null) {
            file.delete()
        } else {
            file.parentFile?.mkdirs()
            file.writeText(value)
        }
    }

    @Test
    fun a_far_countdown_is_approached_by_halves_and_a_near_one_alarmed_at_its_instant() {
        val instant = 15 * 60_000.0
        // Each alarm runs on time, or as late as Android allows an inexact one: three quarters of its lead.
        for (late in listOf(0.0, 0.75)) {
            var now = 0.0
            var wakes = 0
            while (true) {
                val at = Widgets.approach(instant, now)
                if (at == instant) break
                now = at + late * (at - now)
                assertTrue("still before the instant", now < instant)
                wakes++
            }
            assertTrue("the last alarm's lead is a minute or less", instant - now <= 60_000.0)
            assertTrue("$wakes wakes", wakes in 1..4)
        }
        assertEquals(instant, Widgets.approach(instant, instant - 30_000.0), 0.0)
        assertEquals(Double.POSITIVE_INFINITY, Widgets.approach(Double.POSITIVE_INFINITY, 0.0), 0.0)
    }

    @Test
    fun the_apps_request_drops_the_kept_timeline_only_when_the_store_revision_changed() {
        val shown = """[{"date":0.0,"props":{"name":"account A"}}]"""
        val asked = Widgets.answer
        try {
            // 1. Unchanged store revision: visiting the app and stopping offline keeps the last timeline (#3539).
            writeStoreRevision("1")
            val unchanged = "account-unchanged"
            Store(context, unchanged).keep(Timeline.admit(shown), Double.MAX_VALUE)
            val keptUnchanged = ArrayBlockingQueue<String>(1)
            Widgets.answer = { c, k, _, _ ->
                keptUnchanged.put(Store(c, k).timeline()?.current(0.0)?.props ?: "none")
                """{"error":"offline"}"""
            }
            Widgets.request(context, unchanged, true, null, null, fromApp = true)
            assertEquals("""{"name":"account A"}""", keptUnchanged.poll(10, TimeUnit.SECONDS))

            // 2. Changed store revision (e.g. sign-out): APP_REFRESH drops the kept timeline before refresh.
            val changed = "account-changed"
            Store(context, changed).keep(Timeline.admit(shown), Double.MAX_VALUE)
            writeStoreRevision("2")
            val keptChanged = ArrayBlockingQueue<String>(1)
            Widgets.answer = { c, k, _, _ ->
                keptChanged.put(Store(c, k).timeline()?.current(0.0)?.props ?: "none")
                """{"error":"offline"}"""
            }
            Widgets.request(context, changed, true, null, null, fromApp = true)
            assertEquals("none", keptChanged.poll(10, TimeUnit.SECONDS))

            // 3. Corrupt revision counter fails closed and drops the kept timeline.
            val corrupt = "account-corrupt"
            Store(context, corrupt).keep(Timeline.admit(shown), Double.MAX_VALUE)
            writeStoreRevision("corrupt")
            val keptCorrupt = ArrayBlockingQueue<String>(1)
            Widgets.answer = { c, k, _, _ ->
                keptCorrupt.put(Store(c, k).timeline()?.current(0.0)?.props ?: "none")
                """{"error":"offline"}"""
            }
            Widgets.request(context, corrupt, true, null, null, fromApp = true)
            assertEquals("none", keptCorrupt.poll(10, TimeUnit.SECONDS))

            // 4. A store write landing mid-refresh never persists the answer computed under the older revision.
            writeStoreRevision("3")
            val raced = "account-raced"
            val done = ArrayBlockingQueue<Unit>(1)
            Widgets.answer = { _, _, _, _ ->
                writeStoreRevision("4")
                shown
            }
            Widgets.request(context, raced, true, null, null, fromApp = false)
            Widgets.worker.post { done.put(Unit) }
            assertTrue(done.poll(10, TimeUnit.SECONDS) != null)
            assertNull(Store(context, raced).timeline())
        } finally {
            Widgets.answer = asked
        }
    }

    @Test
    fun restore_remaps_overlapping_shifts_cycles_and_unconfigured_slots_in_parallel() {
        val provider = Provider()

        // Overlapping shift: [2, 3] -> [3, 4] must not overwrite 3 or chain 2 into 4.
        Store.configure(context, 2, JSONObject("""{"station":"Palo Alto"}"""))
        Store.configure(context, 3, JSONObject("""{"station":"San Jose"}"""))
        provider.onRestored(context, intArrayOf(2, 3), intArrayOf(3, 4))
        assertNull(Store.configuration(context, 2))
        assertEquals("""{"station":"Palo Alto"}""", Store.configuration(context, 3))
        assertEquals("""{"station":"San Jose"}""", Store.configuration(context, 4))
        assertTrue(storeDir.listFiles().orEmpty().none { it.name.endsWith(".tmp") })

        // Cycle: [3, 4] -> [4, 3] swaps configurations without clobbering either side.
        provider.onRestored(context, intArrayOf(3, 4), intArrayOf(4, 3))
        assertEquals("""{"station":"San Jose"}""", Store.configuration(context, 3))
        assertEquals("""{"station":"Palo Alto"}""", Store.configuration(context, 4))

        // Unconfigured source in an overlapping shift clears any stale file at its target and never chains.
        storeDir.deleteRecursively()
        Store.configure(context, 2, JSONObject("""{"station":"Sunnyvale"}"""))
        Store.configure(context, 4, JSONObject("""{"station":"Stale"}"""))
        provider.onRestored(context, intArrayOf(2, 3), intArrayOf(3, 4))
        assertNull(Store.configuration(context, 2))
        assertEquals("""{"station":"Sunnyvale"}""", Store.configuration(context, 3))
        assertNull(Store.configuration(context, 4))

        // Three-cycle with an unconfigured slot and a preserved identity entry.
        storeDir.deleteRecursively()
        Store.configure(context, 1, JSONObject("""{"station":"A"}"""))
        Store.configure(context, 3, JSONObject("""{"station":"C"}"""))
        Store.configure(context, 9, JSONObject("""{"station":"Keep"}"""))
        provider.onRestored(context, intArrayOf(1, 2, 3, 9), intArrayOf(2, 3, 1, 9))
        assertEquals("""{"station":"C"}""", Store.configuration(context, 1))
        assertEquals("""{"station":"A"}""", Store.configuration(context, 2))
        assertNull(Store.configuration(context, 3))
        assertEquals("""{"station":"Keep"}""", Store.configuration(context, 9))
        assertTrue(storeDir.listFiles().orEmpty().none { it.name.endsWith(".tmp") })
    }

    private fun jvmRequestedStackSize(thread: Thread): Long {
        val unsafeClass = Class.forName("sun.misc.Unsafe")
        val unsafe = unsafeClass.getDeclaredField("theUnsafe").apply { isAccessible = true }.get(null)
        val offset = unsafeClass.getMethod("objectFieldOffset", java.lang.reflect.Field::class.java)
        val getLong = unsafeClass.getMethod("getLong", Any::class.java, Long::class.javaPrimitiveType)
        val direct = Thread::class.java.declaredFields.firstOrNull { it.name == "stackSize" }
        if (direct != null) return getLong.invoke(unsafe, thread, offset.invoke(unsafe, direct)) as Long
        val getObject = unsafeClass.getMethod("getObject", Any::class.java, Long::class.javaPrimitiveType)
        val holderField = Thread::class.java.getDeclaredField("holder")
        val holder = checkNotNull(getObject.invoke(unsafe, thread, offset.invoke(unsafe, holderField)))
        val holderStack = holder.javaClass.getDeclaredField("stackSize")
        return getLong.invoke(unsafe, holder, offset.invoke(unsafe, holderStack)) as Long
    }

    @Test
    fun the_worker_runs_on_an_8_mib_looper_thread() {
        val thread = Widgets.worker.looper.thread
        assertEquals("exact-widgets", thread.name)
        assertEquals(8L shl 20, Widgets.WORKER_STACK_BYTES)
        assertTrue("worker must not use Android's ~1 MiB HandlerThread", thread !is android.os.HandlerThread)
        assertEquals(0L, jvmRequestedStackSize(Thread("default-stack")))
        assertEquals(Widgets.WORKER_STACK_BYTES, jvmRequestedStackSize(thread))
        val ran = ArrayBlockingQueue<Thread>(1)
        Widgets.worker.post { ran.put(Thread.currentThread()) }
        assertEquals(thread, ran.poll(5, TimeUnit.SECONDS))
    }
}
