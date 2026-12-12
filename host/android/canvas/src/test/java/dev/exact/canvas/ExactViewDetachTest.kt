package dev.exact.canvas

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.RenderNode
import android.os.Looper
import android.os.SystemClock
import android.view.Choreographer
import android.view.ViewGroup
import java.nio.IntBuffer
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.LooperMode
import org.robolectric.annotation.RealObject
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowNativeBitmap
import org.robolectric.shadows.ShadowNativeRenderNode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [ExactViewDetachTest.Host::class])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@LooperMode(LooperMode.Mode.PAUSED)
class ExactViewDetachTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun displayFrame(vsync: Long, arrival: Long, fastest: Long, thermal: Int, period: Long) {}
            @JvmStatic @Implementation fun frame(vsync: Boolean): IntArray? = null
            @JvmStatic @Implementation fun requests(): IntArray? = null
            @JvmStatic @Implementation fun timerObservation(a: Boolean, b: Boolean, c: Boolean, d: Boolean) = false
            var due = -1.0
            @JvmStatic @Implementation fun nextDue() = due
            @JvmStatic @Implementation fun timerHeld() = 0
            @JvmStatic @Implementation fun animating(vsyncOnly: Boolean) = false
            @JvmStatic @Implementation fun owed() = false
        }
    }

    class HeldWork {
        val entered = CountDownLatch(1)
        val finish = CountDownLatch(1)
        fun hold() {
            entered.countDown()
            check(finish.await(5, TimeUnit.SECONDS)) { "worker was not released" }
        }
    }

    @Implements(RenderNode::class)
    class Recording : ShadowNativeRenderNode() {
        @RealObject private lateinit var node: RenderNode
        @Implementation fun endRecording() {
            held?.hold()
            Shadow.directlyOn<Any, RenderNode>(node, RenderNode::class.java, "endRecording")
        }
        companion object { var held: HeldWork? = null }
    }

    @Implements(Bitmap::class)
    class Copying : ShadowNativeBitmap() {
        @Implementation fun copy(config: Bitmap.Config, mutable: Boolean): Bitmap {
            check(config == Bitmap.Config.HARDWARE && !mutable)
            held.hold()
            return result
        }
        companion object {
            lateinit var held: HeldWork
            lateinit var result: Bitmap
        }
    }

    private fun view(): ExactView {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        return ExactView(activity, false) {}.also {
            it.started = true
            activity.setContentView(it)
            assertTrue(it.isAttachedToWindow)
        }
    }
    private fun ExactView.detach() {
        (parent as ViewGroup).removeView(this)
        assertFalse("the framework cleared attachment state", isAttachedToWindow)
    }
    private fun field(name: String) = ExactView::class.java.getDeclaredField(name).apply { isAccessible = true }
    @Suppress("UNCHECKED_CAST")
    private fun <T> ExactView.get(name: String): T = field(name).get(this) as T
    private fun ExactView.call(name: String, vararg args: Any?) = ExactView::class.java.declaredMethods
        .single { it.name == name }.apply { isAccessible = true }.invoke(this, *args)

    @Test fun theMainThreadTimerWaitsUntilItsFractionalDeadline() {
        val view = view()
        try {
            val looper = shadowOf(Looper.getMainLooper())
            looper.idle()
            Host.due = 0.8
            view.call("schedule")
            assertEquals(SystemClock.uptimeMillis() + 1, looper.nextScheduledTaskTime.toMillis())
        } finally {
            Host.due = -1.0
            view.detach()
        }
    }

    @Test fun detachCancelsEveryPostedFrame() {
        for (stopped in listOf(false, true)) detachWithFrames(stopped)
    }

    private fun detachWithFrames(stopped: Boolean) {
        val view = view()
        if (stopped) view.running(false, host = false)
        val names = listOf("laterFrame", "regroupFrame", "turn", "sampler", "holder")
        val calls = names.associateWith { 0 }.toMutableMap()
        val frames = Choreographer.getInstance()
        for (name in names) {
            val original = view.get<Choreographer.FrameCallback>(name)
            val observed = Choreographer.FrameCallback { time ->
                calls[name] = calls.getValue(name) + 1
                original.doFrame(time)
            }
            field(name).set(view, observed)
            frames.postFrameCallback(observed)
        }
        for (flag in listOf("laterPosted", "regrouping", "turnPosted", "samplerPosted")) field(flag).setBoolean(view, true)
        field("holdFrom").setLong(view, System.nanoTime())
        var frameDelivered = false
        frames.postFrameCallback { frameDelivered = true }

        view.detach()
        for (flag in listOf("laterPosted", "regrouping", "turnPosted", "samplerPosted")) assertFalse(flag, view.get(flag))
        assertEquals(0L, view.get<Long>("holdFrom"))
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))

        assertTrue("a frame was delivered after detach", frameDelivered)
        for (name in names) assertEquals("$name did not execute", 0, calls.getValue(name))
        assertTrue(view.get<ExecutorService>("worker").isShutdown)
    }

    @Test fun detachStopsAFlingerPostedAfterTheActivityStopped() {
        val view = view()
        view.running(false, host = false)
        val scrolling = view.get<Scrolling>("scrolling")
        val flinger = Scrolling::class.java.getDeclaredField("flinger").apply { isAccessible = true }
        val original = flinger.get(scrolling) as Choreographer.FrameCallback
        var calls = 0
        flinger.set(scrolling, Choreographer.FrameCallback { time -> calls++; original.doFrame(time) })
        // A late snap answer starts a settle after onStop has already set running=false.
        Scrolling::class.java.getDeclaredMethod("settle", Int::class.javaPrimitiveType, Int::class.javaPrimitiveType)
            .apply { isAccessible = true }.invoke(scrolling, 100, 300)
        view.detach()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        assertEquals("the late snap's flinger did not execute", 0, calls)
        val fling = Scrolling::class.java.getDeclaredField("fling").apply { isAccessible = true }
            .get(scrolling) as android.widget.OverScroller
        assertTrue(fling.isFinished)
    }

    /** A waiting row made between streams is drawn by its group once it is made, not only once the next stream records
     * the group again: one the scroll brings near, made here in that frame ([ExactView]'s `makeSoon`), and one that
     * replaces another, made on the worker. */
    @Test fun aWaitingRowMadeBetweenStreamsIsDrawnByItsGroup() {
        val f = { v: Float -> v.toRawBits() }
        for ((top, previous) in listOf(-1f to 0, 10_000f to 5)) {
            val view = view()
            val worker = view.get<ExecutorService>("worker")
            try {
                // The feed's group 7 places row 21, which the stream left waiting: it was out of view.
                val page = IntBuffer.wrap(intArrayOf(20, 7, 17, 21, 0, f(top), 21))
                field("ops").set(view, page)
                assertEquals(false, view.call("retained", page, true))
                view.get<HashMap<Int, RenderNode>>("groups")[7] = RenderNode("group")
                val row = intArrayOf(15, 21, previous, f(200f), f(80f), 1, 16)
                val wait = Structure.Later(IntBuffer.wrap(row), 0, row.size).also { it.top = top }
                view.get<HashMap<Int, Structure.Later>>("laterRows")[21] = wait
                view.get<java.util.ArrayDeque<Structure.Later>>("later").add(wait)
                val main = view.get<Player>("main")
                val rowOf = main.row
                val drawn = ArrayList<Boolean>()
                main.row = { id -> rowOf(id).also { if (id == 21) drawn.add(it != null) } }
                view.get<Choreographer.FrameCallback>("laterFrame").doFrame(0L)
                worker.submit {}.get()
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
                assertEquals("top $top", listOf(true), drawn)
                assertEquals("the completed row is inside group 7", true, view.call("retained", page, true))
                assertEquals("the group already recorded the completed row", listOf(true), drawn)
            } finally {
                view.detach()
            }
            assertTrue(worker.isShutdown)
        }
    }

    @Test fun aDeferredReplacementDrawsItsPredecessorUntilItIsMade() {
        val view = view()
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }
            .get(owner) as LooperThread
        try {
            view.owner = owner
            val width = 200f.toBits()
            val height = 80f.toBits()
            val old = IntBuffer.wrap(intArrayOf(15, 5, 0, width, height, 1, 16))
            view.call("makeRow", old, 0, true)
            val player = view.get<Player>("main")
            val before = checkNotNull(player.row(5))
            val placed = intArrayOf(17, 21, 0, 10_000f.toBits())
            val stream = intArrayOf(15, 21, 5, width, height, 1, 16) + placed + intArrayOf(18, 5)
            view.call("applyStream", IntBuffer.wrap(stream), null)
            val wait = view.get<Map<Int, Structure.Later>>("laterRows").getValue(21)
            assertSame(before, player.row(21))

            view.call("applyStream", IntBuffer.wrap(placed), null)
            assertSame("the retirement waits for the deferred drawing", before, player.row(21))
            view.call("makeOne", wait, true)
            assertEquals(false, view.get<Map<Int, Structure.Later>>("laterRows").containsKey(21))
            assertSame(checkNotNull(view.get<Map<Int, RenderNode>>("rows")[21]), player.row(21))

            view.call("applyStream", IntBuffer.wrap(placed), null)
            assertNull("the retired id goes away after the drawing is made", player.row(5))

            val neverDrawn = intArrayOf(15, 31, 0, width, height, 1, 16)
            val replacesIt = intArrayOf(15, 32, 31, width, height, 1, 16, 18, 31)
            view.call("applyStream", IntBuffer.wrap(neverDrawn), null)
            view.call("applyStream", IntBuffer.wrap(replacesIt), null)
            view.call("applyStream", IntBuffer.allocate(0), null)
            val pending = view.get<Map<Int, Int?>>("pending")
            assertNull("a row with no drawing supplies no predecessor", pending.getValue(32))
            assertFalse(pending.containsKey(31))
        } finally {
            view.detach()
            thread.quitSafely()
            thread.join(5000)
            assertFalse(thread.isAlive)
        }
    }

    @Test fun aPlacementFollowsItsDrawableRowFromFallbackToCompletion() {
        val view = view()
        val held = HeldWork()
        try {
            val row = intArrayOf(15, 5, 0, 200f.toBits(), 80f.toBits(), 1, 16)
            view.call("makeRow", IntBuffer.wrap(row), 0, true)
            val page = IntBuffer.wrap(intArrayOf(17, 21, 0, 0))
            field("ops").set(view, page)
            assertEquals(false, view.call("retained", page, true))
            val worker = view.get<ExecutorService>("worker")
            worker.execute { held.hold() }
            assertTrue(held.entered.await(5, TimeUnit.SECONDS))
            row[1] = 23
            view.call("makeRow", IntBuffer.wrap(row), 0, false)
            assertNull("a new pending row has no predecessor", view.get<Map<Int, Int?>>("pending").getValue(23))
            row[1] = 21; row[2] = 5
            view.call("makeRow", IntBuffer.wrap(row), 0, false)
            val player = view.get<Player>("main")
            assertSame(player.row(5), player.row(21))
            assertEquals("the root can now draw the fallback", false, view.call("retained", page, true))
            held.finish.countDown()
            worker.submit {}.get(5, TimeUnit.SECONDS)
            val shadow = shadowOf(view)
            shadow.clearWasInvalidated()
            shadowOf(Looper.getMainLooper()).idle()
            view.get<Choreographer.FrameCallback>("regroupFrame").doFrame(0L)
            assertTrue("a direct placement needs the new root drawing", shadow.wasInvalidated())
            assertNotSame(player.row(5), player.row(21))
            assertEquals("the completion already requested the new root", true, view.call("retained", page, true))
        } finally { held.finish.countDown(); view.detach() }
    }

    @Test fun completingAnUnplacedWorkerRowDoesNotWakeTheTicker() {
        val view = view()
        try {
            val page = IntBuffer.allocate(0)
            field("ops").set(view, page)
            view.call("retained", page, true)
            var ticks = 0
            view.ticker = object : android.view.View(view.context) { override fun invalidate() { ticks++ } }
            ticks = 0
            view.call("record", 21, 5, RenderNode("unused"), IntBuffer.allocate(0), 0, 0)
            view.get<ExecutorService>("worker").submit {}.get(5, TimeUnit.SECONDS)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
            assertEquals(0, ticks)
        } finally { view.detach() }
    }

    @Test fun aGroupInsideAFilterKeepsItsRecordingOriginOnAPartialPaint() {
        val view = view()
        try {
            val main = view.get<Player>("main")
            main.width = 100; main.height = 100
            val identity = intArrayOf(1, 1f.toBits(), 0, 0, 1f.toBits(), 0, 0)
            val tint = IntArray(20).also { for (i in 0..3) it[i * 6] = 1f.toBits() }
            val filter = intArrayOf(53, 27, 10f.toBits(), 0, 80f.toBits(), 80f.toBits(), 0, 1, 1) + tint
            fun stream(extra: Boolean): IntBuffer {
                val marker = intArrayOf(2, android.graphics.Color.BLUE, 40f.toBits(), 35f.toBits(), 8f.toBits(), 8f.toBits()) + IntArray(8)
                val other = if (extra) intArrayOf(17, 91, 0, 0) else intArrayOf()
                return IntBuffer.wrap(identity + filter + intArrayOf(20, 7) + identity + marker + other + intArrayOf(21, 54))
            }
            fun markerX(page: RenderNode): Int {
                val hw = android.graphics.HardwareRenderer::class.java.getDeclaredMethod("createHardwareBitmap",
                    RenderNode::class.java, Int::class.javaPrimitiveType, Int::class.javaPrimitiveType)
                    .invoke(null, page, 100, 100) as Bitmap
                val copy = hw.copy(Bitmap.Config.ARGB_8888, false)
                return try { (0 until 100).first { copy.getPixel(it, 38) == android.graphics.Color.BLUE } }
                    finally { copy.recycle(); hw.recycle() }
            }
            val page = RenderNode("page").apply { setPosition(0, 0, 100, 100) }
            val initial = stream(false)
            assertEquals(false, view.call("retained", initial, true))
            main.replay(page.beginRecording(), initial, 0, initial.limit())
            page.endRecording()
            val x = markerX(page)
            assertEquals(true, view.call("retained", stream(true), true))
            assertEquals("mounting a sibling keeps the marker at its painted position", x, markerX(page))
        } finally { view.detach() }
    }

    @Test fun aRowDrawsTheSamePixelsAfterAnInlineFrameDropsItsDisplayList() {
        val view = view()
        try {
            val player = view.get<Player>("main")
            val worker = view.get<ExecutorService>("worker")
            val f = { n: Int -> n.toFloat().toBits() }
            val body = intArrayOf(1, f(1), 0, 0, f(1), 0, 0,
                2, android.graphics.Color.BLUE, f(2), f(4), f(9), f(7)) + IntArray(8)
            val draw = IntBuffer.wrap(intArrayOf(15, 1, 0, f(20), f(20), body.size + 1) + body + 16)
            fun pixels(node: RenderNode): IntArray {
                val bitmap = android.graphics.HardwareRenderer::class.java.getDeclaredMethod("createHardwareBitmap",
                    RenderNode::class.java, Int::class.javaPrimitiveType, Int::class.javaPrimitiveType)
                    .invoke(null, node, 20, 20) as Bitmap
                val copy = bitmap.copy(Bitmap.Config.ARGB_8888, false)
                return IntArray(400).also {
                    copy.getPixels(it, 0, 20, 0, 0, 20, 20)
                    copy.recycle(); bitmap.recycle()
                }
            }
            for (shown in listOf(true, false)) {
                view.call("makeRow", draw, 0, shown)
                worker.submit {}.get(5, TimeUnit.SECONDS)
                shadowOf(Looper.getMainLooper()).idle()
                val node = player.row(1)!!
                val before = pixels(node)
                assertEquals(android.graphics.Color.BLUE, before[5 * 20 + 3])
                // While a reorder lift paints this row inline, HWUI drops the detached node's display list.
                node.discardDisplayList()
                assertFalse(node.hasDisplayList())
                assertArrayEquals("row recorded ${if (shown) "on main" else "on the worker"}", before, pixels(player.row(1)!!))
            }
        } finally { view.detach() }
    }

    @Test fun aDetachedViewRecordsNoRows() {
        val view = view()
        view.detach()
        view.call("record", 1, 0, RenderNode("row"), IntBuffer.allocate(0), 0, 0)
        assertTrue(view.get<Map<Int, Int?>>("pending").isEmpty())
    }

    @Test fun aDetachedViewMakesNoHardwarePictures() {
        val view = view()
        view.detach()
        val bitmap = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
        view.call("harden", 1, bitmap)
        assertFalse(bitmap.isRecycled)
        bitmap.recycle()
    }

    @Test @Config(shadows = [Recording::class])
    fun aRecordingCompletedAfterDetachDiscardsItsDisplayList() {
        val view = view()
        val worker = view.get<ExecutorService>("worker")
        val node = RenderNode("row").apply { setPosition(0, 0, 1, 1) }
        val held = HeldWork()
        Recording.held = held
        try {
            view.call("record", 1, 0, node, IntBuffer.allocate(0), 0, 0)
            assertTrue("the recording started", held.entered.await(5, TimeUnit.SECONDS))
            view.detach()
            held.finish.countDown()
            assertTrue(worker.awaitTermination(5, TimeUnit.SECONDS))
            assertTrue("the worker finished its display list", node.hasDisplayList())
            shadowOf(Looper.getMainLooper()).idle()
            assertFalse("the detached row was discarded on main", node.hasDisplayList())
        } finally {
            held.finish.countDown()
            worker.shutdown()
            assertTrue(worker.awaitTermination(5, TimeUnit.SECONDS))
            Recording.held = null
            node.discardDisplayList()
        }
    }

    @Test @Config(shadows = [Copying::class])
    fun aHardwareCopyCompletedAfterDetachIsRecycled() {
        val view = view()
        val worker = view.get<ExecutorService>("worker")
        val bitmap = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
        val hardware = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
        val held = HeldWork()
        Copying.held = held
        Copying.result = hardware
        try {
            view.call("harden", 1, bitmap)
            assertTrue("the hardware copy started", held.entered.await(5, TimeUnit.SECONDS))
            view.detach()
            held.finish.countDown()
            assertTrue(worker.awaitTermination(5, TimeUnit.SECONDS))
            assertFalse("cleanup is still queued on main", hardware.isRecycled)
            shadowOf(Looper.getMainLooper()).idle()
            assertTrue("the detached hardware copy was recycled", hardware.isRecycled)
        } finally {
            held.finish.countDown()
            worker.shutdown()
            assertTrue(worker.awaitTermination(5, TimeUnit.SECONDS))
            bitmap.recycle()
            hardware.recycle()
        }
    }

    @Test fun aBitmapFreedAfterDetachSurvivesAnActiveRecording() {
        freeDuringRecording(beforeDetach = false)
    }

    @Test fun aBitmapFreedBeforeDetachIsRecycledAfterQueuedRecordings() {
        freeDuringRecording(beforeDetach = true)
    }

    private fun freeDuringRecording(beforeDetach: Boolean) {
        val view = view()
        val bitmap = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888)
        view.get<MutableMap<Int, Bitmap>>("images")[1] = bitmap
        val worker = view.get<ExecutorService>("worker")
        val entered = CountDownLatch(1)
        val draw = CountDownLatch(1)
        val recording = worker.submit {
            val player = view.get<Player>("background")
            player.image = {
                entered.countDown()
                check(draw.await(5, TimeUnit.SECONDS)) { "recording was not released" }
                bitmap
            }
            val node = RenderNode("row")
            val canvas = node.beginRecording(1, 1)
            try {
                val ops = IntBuffer.wrap(intArrayOf(8, 1, 0, 0, 1f.toBits(), 1f.toBits()))
                player.replay(canvas, ops, 0, ops.limit())
                assertFalse("the recording still owns its bitmap", bitmap.isRecycled)
            } finally {
                node.endRecording()
                node.discardDisplayList()
            }
        }
        try {
            assertTrue("recording entered replay", entered.await(5, TimeUnit.SECONDS))
            if (!beforeDetach) view.detach()
            view.call("ingest", IntBuffer.wrap(intArrayOf(12, 1)), 0, 2)
            if (beforeDetach) view.detach()
            shadowOf(Looper.getMainLooper()).idle()
            assertTrue(view.get<Map<Int, Bitmap>>("images").isEmpty())
            assertFalse("pixels remain owned by the held recording", bitmap.isRecycled)
            draw.countDown()
            recording.get(5, TimeUnit.SECONDS)
            assertTrue(worker.awaitTermination(5, TimeUnit.SECONDS))
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals("only a release queued before shutdown recycles", beforeDetach, bitmap.isRecycled)
        } finally {
            draw.countDown()
            worker.shutdown()
            if (worker.awaitTermination(5, TimeUnit.SECONDS)) bitmap.recycle()
        }
    }
}
