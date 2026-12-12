package dev.exact.canvas

import android.app.Activity
import android.graphics.RenderNode
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.ViewConfiguration
import java.time.Duration
import java.util.concurrent.CountDownLatch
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
import org.robolectric.shadows.ShadowChoreographer
import org.robolectric.util.ReflectionHelpers.ClassParameter
import org.robolectric.util.ReflectionHelpers.callInstanceMethod
import org.robolectric.util.ReflectionHelpers.getField

internal fun withMainSyncBarrier(work: () -> Unit) {
    val looper = Looper.getMainLooper()
    val barrier = callInstanceMethod<Int>(looper.queue, "postSyncBarrier")
    try { work() } finally {
        callInstanceMethod<Unit>(looper.queue, "removeSyncBarrier", ClassParameter.from(Int::class.javaPrimitiveType, barrier))
    }
    shadowOf(looper).idle()
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [OwnerBackgroundTest.Host::class])
@LooperMode(LooperMode.Mode.PAUSED)
class OwnerBackgroundTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            val visibility = ArrayList<Boolean>()
            @JvmStatic @Implementation fun hidden(hidden: Boolean, eligible: Boolean) { visibility.add(hidden) }
            var due = 0L
            var ticks = 0
            var frames = 0
            var frameDemand = false
            var pending = false
            var delivered = 0
            var applying = false
            var paint: IntArray? = null
            var onFrame: (() -> Unit)? = null
            var chromeStatement: IntArray? = null
            var request: IntArray? = null
            var scrollScale = 1f
            var logicalY = 0f
            var recordedY = 0f
            var scrollStatement: IntArray? = null
            val samples = ArrayList<Float>()
            val touches = ArrayList<Triple<Int, Float, Long>>()
            @JvmStatic @Implementation fun touch(action: Int, x: Float, y: Float, tool: Int, at: Long, crossing: Int): IntArray? {
                touches.add(Triple(action, y, at))
                return null
            }
            fun statement() = intArrayOf(
                scrollScale.toBits(), 1, 2 or 4 or 8, 0,
                0, logicalY.toBits(), 0, recordedY.toBits(), 0, 500f.toBits(), 0, 0,
            )
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun start(width: Int, height: Int, scale: Float, dir: String, store: String, live: Boolean) = true
            @JvmStatic @Implementation fun fds() = IntArray(0)
            @JvmStatic @Implementation fun background(applying: Boolean): Double {
                Host.applying = applying
                if (SystemClock.uptimeMillis() >= due) { ticks++; due += 30000 }
                if (pending) { pending = false; delivered++ }
                return (due - SystemClock.uptimeMillis()).toDouble()
            }
            @JvmStatic @Implementation fun frame(vsync: Boolean): IntArray? { frames++; onFrame?.invoke(); return paint.also { paint = null } }
            @JvmStatic @Implementation fun pendingPictures(): IntArray? = null
            @JvmStatic @Implementation fun requests(): IntArray? = request.also { request = null }
            @JvmStatic @Implementation fun scrollers(): IntArray? = scrollStatement.also { scrollStatement = null }
            /** The scrolls and windows exact2 took, in order. */
            val taken = ArrayList<String>()
            @JvmStatic @Implementation fun scroll(dy: Float) { taken.add("scroll $dy") }
            @JvmStatic @Implementation fun window(width: Int, height: Int, scale: Float, insets: IntArray) {
                taken.add("window $scale")
            }
            @JvmStatic @Implementation fun scrolled(id: Int, dx: Float, dy: Float, rev: Int) {
                taken.add("scrolled $dy")
                samples.add(dy)
                logicalY = (logicalY + dy / scrollScale).coerceIn(0f, 500f)
                scrollStatement = statement()
            }
            @JvmStatic @Implementation fun scrollDrag(id: Int, ended: Boolean, vx: Float, vy: Float, rest: Boolean, restX: Float, restY: Float, flings: Boolean) {}
            @JvmStatic @Implementation fun fields(): IntArray? = null
            @JvmStatic @Implementation fun bars(): IntArray? = null
            @JvmStatic @Implementation fun chrome(): IntArray? = chromeStatement.also { chromeStatement = null }
            @JvmStatic @Implementation fun timerHeld() = 0
            @JvmStatic @Implementation fun animating(vsyncOnly: Boolean) = frameDemand
            @JvmStatic @Implementation fun displayFrame(vsync: Long, arrival: Long, fastest: Long, thermal: Int, period: Long) {}
            var owing = false
            @JvmStatic @Implementation fun owed() = owing
            @JvmStatic @Implementation fun nextDue() = (due - SystemClock.uptimeMillis()).toDouble()
            var moves = false
            @JvmStatic @Implementation fun moved() = moves
            var drivenFeed: IntArray? = null
            @JvmStatic @Implementation fun driven(): IntArray? = drivenFeed
            @JvmStatic @Implementation fun painted(): IntArray? = null
            var streamScale = 1f
            @JvmStatic @Implementation fun streamScale(): Float = streamScale
            @JvmStatic @Implementation fun storeDrain(ms: Int) = true
        }
    }

    @Test fun anOwnerlessMoveEchoLeavesTheNextTurnToTheScrollStep() {
        val activity = Robolectric.buildActivity(Activity::class.java).get()
        val view = ExactView(activity, false) {}
        val paused = ShadowChoreographer.isPaused()
        ShadowChoreographer.setPaused(true)
        Host.frameDemand = true
        try {
            Host.paint = intArrayOf(22, 0)
            view.pump(vsync = true)
            assertFalse(getField<Boolean>(view, "turnPosted"))
            view.step()
            assertTrue(getField<Boolean>(view, "turnPosted"))
        } finally {
            Host.frameDemand = false
            ShadowChoreographer.setPaused(paused)
        }
    }

    @Test fun aStepThatOnlyMovesMakesNoFrameAndStillDoesWhatFollowsOne() {
        // The turn the move posts runs only when this test moves the clock. Unpaused, Robolectric delivers a vsync
        // the moment one is asked for, so the turn could run, and run again while a frame is demanded, before the
        // counts below are read.
        val wasPaused = ShadowChoreographer.isPaused()
        ShadowChoreographer.setPaused(true)
        Host.due = SystemClock.uptimeMillis() + 30000
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
        val handler = Owner::class.java.getDeclaredField("handler").apply { isAccessible = true }.get(owner) as Handler
        val timer = Owner::class.java.getDeclaredField("timer").apply { isAccessible = true }.get(owner) as Runnable
        val turnPosted = Owner::class.java.getDeclaredField("turnPosted").apply { isAccessible = true }
        val looper = shadowOf(thread.looper)
        val chrome = ArrayList<Int>()
        val requests = ArrayList<Int>()
        owner.chrome = { chrome += it[0] }
        owner.asked = { words, _ -> requests += words[0] }
        try {
            val frames = Host.frames
            owner.ask {
                handler.removeCallbacks(timer)
                Host.moves = true
                Host.owing = true
                Host.frameDemand = true
                Host.chromeStatement = intArrayOf(7)
                Host.request = intArrayOf(Requests.ORIENTATION)
            }
            owner.scrolled(1, 0f, 10f, 0, 1)
            owner.ask { }
            assertEquals("no frame", frames, Host.frames)
            assertTrue("a display turn is posted", turnPosted.getBoolean(owner))
            assertTrue("the paint the move owes is timed", handler.hasCallbacks(timer))
            Host.frameDemand = false
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals("the chrome still goes", listOf(7), chrome)
            assertEquals("platform requests still go", listOf(Requests.ORIENTATION), requests)

            val due = SystemClock.uptimeMillis() + 5
            val timerFrames = ArrayList<Long>()
            owner.ask {
                handler.removeCallbacks(timer)
                Host.due = due
                Host.onFrame = {
                    timerFrames += SystemClock.uptimeMillis()
                    Host.due += 30000
                    Host.owing = false
                }
            }
            owner.scrolled(1, 0f, 10f, 0, 2)
            owner.ask { }
            assertTrue(handler.hasCallbacks(timer))
            looper.idleFor(Duration.ofMillis(4))
            assertTrue(timerFrames.isEmpty())
            looper.idleFor(Duration.ofMillis(1))
            assertEquals(listOf(due), timerFrames)

            val afterTimer = owner.ask { Host.moves = false; Host.onFrame = null; Host.frames }
            owner.scrolled(1, 0f, 10f, 0, 3)
            owner.ask { }
            assertTrue("a step that does more makes its frame", Host.frames > afterTimer)
        } finally {
            owner.ask {
                Host.moves = false; Host.owing = false; Host.frameDemand = false
                Host.chromeStatement = null; Host.request = null; Host.onFrame = null
            }
            handler.removeCallbacksAndMessages(null)
            thread.quitSafely(); thread.join(5000)
            ShadowChoreographer.setPaused(wasPaused)
            assertFalse(thread.isAlive)
        }
    }

    private fun withOwner(work: (Owner) -> Unit) {
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
        try { work(owner) } finally {
            owner.ask {
                Host.paint = null; Host.chromeStatement = null; Host.request = null; Host.scrollStatement = null
                Host.streamScale = 1f
            }
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
        }
    }

    @Test fun aQueuedLiftKeepsItsHistoryAfterTheReaderRecyclesIt() = withOwner { owner ->
        owner.ask { Host.touches.clear() }
        val drain = CountDownLatch(1)
        owner.tell { check(drain.await(5, TimeUnit.SECONDS)) }
        val up = MotionEvent.obtain(100, 108, MotionEvent.ACTION_MOVE, 20f, 40f, 0)
        try {
            up.addBatch(116, 20f, 50f, 1f, 1f, 0)
            up.addBatch(118, 20f, 52f, 1f, 1f, 0)
            up.action = MotionEvent.ACTION_UP
            owner.touch(1, up.x, up.y, MotionEvent.TOOL_TYPE_FINGER, 0L, 118_000_000L, up)
            up.offsetLocation(0f, 100f)
        } finally {
            up.recycle()
            drain.countDown()
        }
        assertEquals(
            listOf(Triple(5, 40f, 108_000_000L), Triple(5, 50f, 116_000_000L), Triple(1, 52f, 118_000_000L)),
            owner.ask { Host.touches.toList() },
        )
    }

    @Test fun aDriversScrollThatMovesNothingIsStillPublished() = withOwner { owner ->
        // A driver's scroll up from the top: exact2 draws nothing and states no scroller the reader is told of. It
        // publishes where the feed stopped, which takes the scroll from what the reader has yet to hear of.
        val feed = intArrayOf(1, 0, 0, 0, 400f.toBits(), 0)
        owner.ask { owner.queue.clear(); Host.drivenFeed = feed }
        try {
            owner.scroll(-40f, 1)
            owner.ask { }
            val p = owner.queue.single()
            assertNull(p.ops)
            assertEquals(1, p.seq)
            assertSame(feed, p.driven)
        } finally {
            owner.ask { Host.drivenFeed = null }
        }
    }

    @Test fun aScrollSentAfterAWindowChangeIsTakenAfterIt() = withOwner { owner ->
        // A driver's and a finger's 20 px at 2x, the window to 3x, then 60 px of each, before the exact thread takes any:
        // exact2 takes the first two in the 2x window and the rest in the 3x one, as the reader sent them.
        owner.ask { Host.taken.clear() }
        val drain = CountDownLatch(1)
        owner.tell { check(drain.await(5, TimeUnit.SECONDS)) }
        val before: Int
        val after: Int
        try {
            before = owner.scroll(20f, 1)
            assertEquals(before, owner.scrolled(1, 0f, 20f, 0, 2))
            owner.window(300, 600, 3f, IntArray(16))
            after = owner.scroll(60f, 3)
            assertEquals(after, owner.scrolled(1, 0f, 60f, 0, 4))
        } finally {
            drain.countDown()
        }
        assertEquals(listOf("scrolled 20.0", "scroll 20.0", "window 3.0", "scrolled 60.0", "scroll 60.0"),
            owner.ask { Host.taken.toList() })
        assertEquals(before + 1, after)
    }

    @Test fun anAdoptingReaderTakesNoScrollOfTheLastOne() = withOwner { owner ->
        // The last reader's moves and driver scrolls, owed when the new one's boot runs, on both sides of a window
        // change: exact2 takes none of them, and emptied steps make no JNI call or publication.
        assertTrue(owner.boot(64, 64, 1f, "", "", false) {})
        owner.ask { }
        shadowOf(Looper.getMainLooper()).idle()
        owner.endColdDraw()
        owner.ask { Host.taken.clear(); owner.queue.clear() }
        val drain = CountDownLatch(1)
        owner.tell { check(drain.await(5, TimeUnit.SECONDS)) }
        try {
            assertFalse(owner.boot(64, 64, 1f, "", "", false) {})
            owner.scrolled(1, 0f, 20f, 0, 1)
            owner.scroll(10f, 2)
            owner.window(300, 600, 3f, IntArray(16))
            owner.scrolled(1, 0f, 60f, 0, 3)
            owner.scroll(30f, 4)
        } finally {
            drain.countDown()
        }
        assertEquals(listOf("window 3.0"), owner.ask { Host.taken.toList() })
        assertTrue(owner.queue.isEmpty())
        shadowOf(Looper.getMainLooper()).idle()
    }

    @Test fun cancellingDriverScrollsWithAFingerMoveStillDriveAndPublish() = withOwner { owner ->
        // Cancelling driver scrolls batched with a finger move in one step (open, or closed by a window change) still
        // call Native.scroll(0f) and publish seq + driven even when Native.moved() is true.
        val feed = intArrayOf(2, 50f.toBits(), 0, 0, 400f.toBits(), 0)
        owner.ask {
            owner.queue.clear()
            Host.taken.clear()
            Host.moves = true
            Host.drivenFeed = feed
        }
        try {
            val openDrain = CountDownLatch(1)
            owner.tell { check(openDrain.await(5, TimeUnit.SECONDS)) }
            try {
                val s1 = owner.scroll(20f, 1)
                assertEquals(s1, owner.scrolled(2, 0f, 100f, 0, 2))
                assertEquals(s1, owner.scroll(-20f, 3))
            } finally {
                openDrain.countDown()
            }
            assertEquals(listOf("scrolled 100.0", "scroll 0.0"), owner.ask { Host.taken.toList() })
            val p1 = owner.queue.single()
            assertNull(p1.ops)
            assertEquals(3, p1.seq)
            assertSame(feed, p1.driven)

            owner.ask { owner.queue.clear(); Host.taken.clear() }
            val closedDrain = CountDownLatch(1)
            owner.tell { check(closedDrain.await(5, TimeUnit.SECONDS)) }
            try {
                val s2 = owner.scroll(20f, 4)
                assertEquals(s2, owner.scrolled(2, 0f, 100f, 0, 5))
                assertEquals(s2, owner.scroll(-20f, 6))
                owner.window(300, 600, 2f, IntArray(16))
            } finally {
                closedDrain.countDown()
            }
            assertEquals(listOf("scrolled 100.0", "scroll 0.0", "window 2.0"), owner.ask { Host.taken.toList() })
            val p2 = owner.queue.single()
            assertNull(p2.ops)
            assertEquals(6, p2.seq)
            assertSame(feed, p2.driven)
        } finally {
            owner.ask {
                Host.moves = false
                Host.drivenFeed = null
                Host.scrollStatement = null
                Host.logicalY = 0f
            }
        }
    }

    @Test fun aQueuedStreamIsPublishedAtTheScaleItWasRecordedAt() = withOwner { owner ->
        // A driver's move recorded at 2x, delivered after the window went to 3x with no statement of its scale: its
        // translations are 2x pixels.
        owner.window(300, 600, 3f, IntArray(16))
        val move = intArrayOf(22, 1, 1, 0, (-200f).toBits())
        owner.sync { owner.queue.clear(); Host.paint = move; Host.streamScale = 2f }
        owner.ask { }
        val p = owner.queue.single()
        assertSame(move, p.ops!!.array())
        assertEquals(2f, p.scale, 0f)
    }

    private fun turn(word: Int) {
        Host.paint = IntArray(0)
        Host.chromeStatement = intArrayOf(word)
    }

    private class ScrollReader(activity: Activity, owner: Owner, scale: Float, start: Float, recorded: Float) {
        val view = ExactView(activity, false) {}
        val group = RenderNode("group")
        val slop = ViewConfiguration.get(activity).scaledTouchSlop
        private val scrolling = getField<Scrolling>(view, "scrolling")
        private var time = 0L

        init {
            view.deviceScale = scale
            view.owner = owner
            view.ownerStarted(true)
            getField<HashMap<Int, RenderNode>>(view, "groups")[1] = group
            owner.sync {
                Host.streamScale = scale
                Host.samples.clear()
                Host.scrollScale = scale
                Host.logicalY = start
                Host.recordedY = recorded
                Host.scrollStatement = Host.statement()
            }
            assertTrue(view.publish())
            touch(MotionEvent.ACTION_DOWN, 400f)
            scrolling.under(scrolling.serial, intArrayOf(
                0, 1, 0, 1, 2 or 4 or 8, 0, 0, (start * scale).toBits(),
                0, (500f * scale).toBits(), 0, 0, 400f.toBits(), 800f.toBits(),
            ))
        }

        fun move(travel: Float) = touch(MotionEvent.ACTION_MOVE, 400f - slop - travel)

        private fun touch(action: Int, y: Float) {
            val event = MotionEvent.obtain(0, time, action, 100f, y, 0)
            time += 10
            scrolling.touch(event)
            event.recycle()
        }
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aMoveAfterAGroupUpdateKeepsTheRootDrawing() = withOwner { owner ->
        val activity = Robolectric.buildActivity(Activity::class.java).get()
        val view = ExactView(activity, false) {}
        view.owner = owner
        view.ownerStarted(true)
        var ticks = 0
        view.ticker = object : android.view.View(activity) { override fun invalidate() { ticks++ } }
        val player = getField<Player>(view, "main")
        var field = RenderNode("search")
        player.native = { field }
        fun paint(outside: Int, inside: Int): IntArray {
            fun rect(color: Int) = intArrayOf(2, color, 0, 0, 32f.toBits(), 32f.toBits()) + IntArray(8)
            val search = intArrayOf(28, 1, 4, 0, 0, 32f.toBits(), 32f.toBits()) + IntArray(9)
            return search + rect(outside) + intArrayOf(20, 7) + rect(inside) + intArrayOf(17, 42, 0, 0, 21)
        }
        fun queue(words: IntArray) {
            owner.queue.add(Owner.Pub(0, java.nio.IntBuffer.wrap(words), words[0] == 22, 0, 7, 1f, null, null, null, null))
        }
        val move = intArrayOf(22, 1, 7, 0, (-10f).toBits())
        queue(paint(-1, -1))
        assertTrue(view.publish())
        val root = RenderNode("page")
        view.draw(root.beginRecording(64, 64))
        root.endRecording()
        val group = checkNotNull(view.group(7))
        val shadow = shadowOf(view)
        shadow.clearWasInvalidated()
        ticks = 0
        queue(paint(-1, 0))
        queue(move)
        assertTrue(view.publish())
        assertEquals("the retained group requests a frame through the ticker", 1, ticks)
        assertEquals(-10f, group.translationY, 0f)
        assertFalse(shadow.wasInvalidated())
        var rowDraws = 0
        val row = player.row
        player.row = { id -> rowDraws++; row(id) }
        queue(paint(0, 0))
        queue(paint(0, -1))
        queue(move)
        assertTrue(view.publish())
        assertTrue("changed content outside the group invalidates the view", shadow.wasInvalidated())
        assertEquals(1, ticks)
        assertEquals("the changed group waits for that root recording", 0, rowDraws)
        view.draw(root.beginRecording(64, 64))
        root.endRecording()
        assertEquals(1, rowDraws)
        shadow.clearWasInvalidated()
        field = RenderNode("replacement search")
        queue(paint(0, -1))
        assertTrue(view.publish())
        assertTrue("a replacement field at the same ID changes the root", shadow.wasInvalidated())
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun twoMovesInOneOwnerDrainKeepThePredictedPixel() = withOwner { owner ->
        val activity = Robolectric.buildActivity(Activity::class.java).get()
        val reader = ScrollReader(activity, owner, 2.625f, 0.1875f, 0f)
        val drain = CountDownLatch(1)
        owner.tell { check(drain.await(5, TimeUnit.SECONDS)) }
        try {
            reader.move(5f)
            reader.move(10f)
            assertEquals(-11f, reader.group.translationY, 0f)
        } finally {
            drain.countDown()
        }
        owner.ask { }
        assertTrue(reader.view.publish())
        assertEquals("placement after acknowledgement", -11f, reader.group.translationY, 0f)
        assertEquals(listOf(10f), owner.ask { Host.samples.toList() })

        // PendingScrolls mirrors Owner.step: same-step runs merge, while separate steps, turns, or other scrollers do not.
        val merged = PendingScrolls()
        merged.finger(1, 1, 1, 0f, 5f, 2.625f, rev = 0)
        merged.finger(2, 1, 1, 0f, 5f, 2.625f, rev = 0)
        assertEquals(11f, paintedPixel(merged.replay(1, false, 0.1875f, 0f, 500f) * 2.625f), 0f)
        val split = PendingScrolls()
        split.finger(1, 1, 1, 0f, 5f, 2.625f, rev = 0)
        split.finger(2, 2, 1, 0f, 5f, 2.625f, rev = 0)
        assertEquals(10f, paintedPixel(split.replay(1, false, 0.1875f, 0f, 500f) * 2.625f), 0f)
        val interleaved = PendingScrolls()
        interleaved.finger(1, 1, 1, 0f, 5f, 2.625f, rev = 0)
        interleaved.finger(2, 1, 2, 0f, 1f, 2.625f, rev = 0)
        interleaved.finger(3, 1, 1, 0f, 5f, 2.625f, rev = 0)
        assertEquals(10f, paintedPixel(interleaved.replay(1, false, 0.1875f, 0f, 500f) * 2.625f), 0f)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aQueuedRecordingUsesItsOwnDensityAfterADisplayChange() = withOwner { owner ->
        val activity = Robolectric.buildActivity(Activity::class.java).get()
        val metrics = activity.resources.displayMetrics
        val previousDensity = metrics.density
        try {
            metrics.density = 2f
            val reader = ScrollReader(activity, owner, 2f, 99f, 198f)
            reader.move(2f)
            assertEquals(-2f, reader.group.translationY, 0f)
            owner.ask { }
            assertNotNull(owner.queue.peek())
            metrics.density = 3f
            assertTrue(reader.view.publish())
            assertEquals("placement after acknowledgement", -2f, reader.group.translationY, 0f)
        } finally {
            metrics.density = previousDensity
        }
    }

    @Test fun aColdPlatformRequestPrecedesBootCompletionThroughTheBarrier() = withOwner { owner ->
        val main = shadowOf(Looper.getMainLooper())
        val calls = ArrayList<String>()
        val landscape = intArrayOf(Requests.ORIENTATION, 0, 5, 1, 0b1100, 0, 0, 0)
        owner.chrome = { calls += "chrome ${it[0]}" }
        owner.asked = { words, _ -> assertArrayEquals(landscape, words); calls += "orientation" }
        withMainSyncBarrier {
            assertTrue(owner.boot(64, 64, 1f, "", "", false, started = {
                turn(1)
                Host.request = landscape
            }) { calls += "done $it" })
            owner.ask { }
            main.idle()
            assertEquals(listOf("chrome 1", "orientation", "done true"), calls)
        }
    }

    @Test fun queuedColdChromeDoesNotReachTheAdoptingReader() = withOwner { owner ->
        val main = shadowOf(Looper.getMainLooper())
        val calls = ArrayList<String>()
        owner.chrome = { calls += "cold chrome ${it[0]}" }
        withMainSyncBarrier {
            assertTrue(owner.boot(64, 64, 1f, "", "", false, started = { turn(1) }) { calls += "cold done $it" })
            owner.ask { }
            owner.chrome = { calls += "adopted chrome ${it[0]}" }
            assertFalse(owner.boot(80, 64, 1f, "", "", false, started = { turn(2) }) { calls += "adopted done $it" })
            owner.ask { }
            main.idle()
            assertEquals(listOf("cold done true"), calls)
        }
        assertEquals(listOf("cold done true", "adopted chrome 2", "adopted done true"), calls)
    }

    @Test fun adoptionKeepsOlderChromeAndTheRestoredAlertAheadOfCompletion() = withOwner { owner ->
        val main = shadowOf(Looper.getMainLooper())
        val calls = ArrayList<String>()
        val alert = intArrayOf(Requests.SURFACE, 0, 10, 1, Surfaces.ALERT, 0, 0, 0, 64, 64, 0, 0, 0)
        owner.published = { calls += "published" }
        owner.chrome = { calls += "chrome ${it[0]}" }
        owner.asked = { words, _ -> assertArrayEquals(alert, words); calls += "alert" }
        assertTrue(owner.boot(64, 64, 1f, "", "", false) {})
        owner.ask { }
        main.idle()
        owner.endColdDraw()
        withMainSyncBarrier {
            owner.sync { turn(1) }
            val hold = owner.boot(64, 64, 1f, "", "", false, started = {
                turn(2)
                Host.request = alert
            }) { calls += "done $it" }
            owner.ask { }
            main.idle()
            assertEquals("adoption work waits for the traversal", emptyList<String>(), calls)
            assertFalse("adoption leaves drawing to the platform", hold)
        }
        assertEquals(listOf("published", "chrome 1", "chrome 2", "alert", "done true"), calls)
    }

    @Test fun bootWhileStoppedKeepsCompletionAndResumedChromeInQueueOrder() = withOwner { owner ->
        val main = shadowOf(Looper.getMainLooper())
        val calls = ArrayList<String>()
        owner.published = { calls += "published" }
        owner.chrome = { calls += "chrome ${it[0]}" }
        // First a Headless boot, then another boot after the owner has run and stopped.
        repeat(2) {
            calls.clear()
            owner.running(false)
            withMainSyncBarrier {
                val hold = owner.boot(64, 64, 1f, "", "", false, started = { turn(1) }) { calls += "done $it" }
                owner.ask { }
                assertTrue(owner.queue.isEmpty())
                main.idle()
                assertEquals("completion waits for the traversal even without a frame", emptyList<String>(), calls)
                assertFalse("a stopped boot leaves drawing to the platform", hold)
                owner.running(true)
                owner.ask { }
                main.idle()
                assertEquals("resumed chrome waits for the traversal too", emptyList<String>(), calls)
            }
            assertEquals(listOf("done true", "published", "chrome 1"), calls)
        }
    }

    @Test fun anOverrunningTurnStillRequestsVsyncForFrameTasks() {
        val owner = Owner(false, false, 0) { "0" }
        fun field(name: String) = Owner::class.java.getDeclaredField(name).apply { isAccessible = true }
        val thread = field("thread").get(owner) as LooperThread
        val handler = field("handler").get(owner) as Handler
        val schedule = Owner::class.java.getDeclaredMethod("schedule").apply { isAccessible = true }
        try {
            owner.ask {
                Host.due = SystemClock.uptimeMillis() + 30000
                Host.frameDemand = true
                field("late").setBoolean(owner, true)
                schedule.invoke(owner)
                assertTrue("frame tasks need a display callback even after a late turn", field("turnPosted").getBoolean(owner))
            }
        } finally {
            Host.frameDemand = false
            owner.running(false)
            owner.ask { }
            handler.removeCallbacksAndMessages(null)
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
        }
    }

    @Test fun mainThreadVisibilityPublishesBeforeTurningTheReader() {
        val previousOwner = Exact.owner
        val previousTurned = Exact.turned
        Exact.owner = null
        Host.visibility.clear()
        var turns = 0
        try {
            Exact.turned = {}
            Exact.hidden(true)
            Exact.turned = {
                assertEquals("the foreground flag precedes the reader turn", listOf(true, false), Host.visibility)
                turns++
            }
            Exact.hidden(false)
            assertEquals("owner=0 produces after returning to the foreground", 1, turns)
        } finally {
            Exact.turned = {}
            Exact.hidden(false)
            Exact.owner = previousOwner
            Exact.turned = previousTurned
        }
    }

    @Test fun stoppedOwnerRunsTimersAndRepliesWithoutPublishingFramesAndResumes() {
        Host.due = SystemClock.uptimeMillis() + 30000
        Host.ticks = 0; Host.frames = 0; Host.delivered = 0; Host.pending = false
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
        val handler = Owner::class.java.getDeclaredField("handler").apply { isAccessible = true }.get(owner) as Handler
        val timer = Owner::class.java.getDeclaredField("timer").apply { isAccessible = true }.get(owner) as Runnable
        try {
            owner.running(false)
            owner.ask { }
            assertTrue("the stopped owner keeps its task deadline", handler.hasCallbacks(timer))
            repeat(3) {
                shadowOf(thread.looper).idleFor(Duration.ofSeconds(30))
                owner.ask { }
                assertEquals(it + 1, Host.ticks)
            }
            owner.call { Host.pending = true }
            owner.ask { }
            assertEquals(1, Host.delivered)
            assertEquals(0, Host.frames)
            assertTrue(owner.queue.isEmpty())
            owner.running(true)
            owner.ask { }
            assertEquals(1, Host.frames)
            assertTrue(handler.hasCallbacks(timer))
        } finally {
            handler.removeCallbacksAndMessages(null)
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
        }
    }
    @Test fun stoppedOwnerDiscardsPaintButWaitsForOutstandingMainThreadWork() {
        Host.due = SystemClock.uptimeMillis() + 30000
        val owner = Owner(false, false, 0) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
        val handler = Owner::class.java.getDeclaredField("handler").apply { isAccessible = true }.get(owner) as Handler
        val reports = Owner::class.java.getDeclaredField("timerReports").apply { isAccessible = true }.get(owner) as TimerReports
        val reader = Any()
        try {
            owner.ask {
                reports.replace(reader)
                reports.report(reader, false, false, 0)
                val publication = reports.publish()
                owner.queue.add(Owner.Pub(publication, null, false, 0, 0, 1f, null, null, null, null))
                assertEquals(0, reports.mainWork)
            }
            owner.running(false)
            owner.ask { }
            assertFalse("the discarded publication no longer blocks idle", Host.applying)
            assertTrue(owner.queue.isEmpty())
            owner.call { reports.mainWork++ }
            owner.ask { }
            assertTrue("outstanding main-thread work blocks idle", Host.applying)
        } finally {
            handler.removeCallbacksAndMessages(null)
            thread.quitSafely(); thread.join(5000)
            assertFalse(thread.isAlive)
        }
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

    private fun runBounded(name: String, boundMs: Long = 5000L, work: () -> Unit): Throwable? {
        val result = java.util.concurrent.CompletableFuture<Throwable?>()
        val t = Thread({
            try { work(); result.complete(null) } catch (e: Throwable) { result.complete(e) }
        }, name).apply { isDaemon = true; start() }
        val thrown = try {
            result.get(boundMs, TimeUnit.MILLISECONDS)
        } catch (e: java.util.concurrent.TimeoutException) {
            t.interrupt()
            throw AssertionError("$name hung past ${boundMs}ms", e)
        }
        t.join(5000)
        assertFalse("$name did not exit", t.isAlive)
        return thrown
    }

    private fun runOnMainBounded(name: String, boundMs: Long = 2000L, work: () -> Unit): Throwable? {
        assertSame(Looper.getMainLooper(), Looper.myLooper())
        val caller = Thread.currentThread()
        val done = CountDownLatch(1)
        val timedOut = java.util.concurrent.atomic.AtomicBoolean(false)
        val watchdog = Thread({
            if (!done.await(boundMs, TimeUnit.MILLISECONDS)) {
                timedOut.set(true)
                caller.interrupt()
            }
        }, "$name-watchdog").apply { isDaemon = true; start() }
        val thrown = try {
            work(); null
        } catch (e: Throwable) {
            e
        } finally {
            done.countDown()
            watchdog.join(5000)
            Thread.interrupted()
        }
        if (timedOut.get()) throw AssertionError("$name hung past ${boundMs}ms (caught $thrown)")
        return thrown
    }

    @Suppress("UNCHECKED_CAST")
    private fun ownerWaiters(owner: Owner): MutableSet<java.util.concurrent.FutureTask<*>> =
        Owner::class.java.getDeclaredField("waiters").apply { isAccessible = true }
            .get(owner) as MutableSet<java.util.concurrent.FutureTask<*>>

    private fun awaitOwnerWaitersQueued(
        owner: Owner,
        handler: Handler,
        expectedCount: Int,
        waiters: List<Pair<Thread, () -> Boolean>>,
    ) {
        val registered = ownerWaiters(owner)
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (waiters.none { it.second() } && System.nanoTime() < deadline) {
            val snapshot = registered.toList()
            val allParked = waiters.all { (t, _) ->
                t.state == Thread.State.WAITING || t.state == Thread.State.TIMED_WAITING
            }
            if (snapshot.size == expectedCount && snapshot.all { handler.hasCallbacks(it) } && allParked) return
            Thread.sleep(5)
        }
        val states = waiters.joinToString { "${it.first.name}=${it.first.state}(done=${it.second()})" }
        throw AssertionError("waiters did not enqueue on owner handler before timeout (registered=${registered.size}, $states)")
    }

    @Test fun ownerThreadRequestsDeclaredStackSizeAndOwnsHandlerLooper() {
        val owner = Owner(false, false, android.os.Process.THREAD_PRIORITY_DISPLAY) { "0" }
        val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as Thread
        val handler = Owner::class.java.getDeclaredField("handler").apply { isAccessible = true }.get(owner) as Handler
        val previousHandoff = Exact.backHandoff
        val previousOwner = Exact.owner
        try {
            assertEquals("exact", thread.name)
            assertEquals(8L shl 20, OWNER_STACK_BYTES)
            assertSame("handler must use the owner thread's looper", thread, handler.looper.thread)
            assertEquals(0L, jvmRequestedStackSize(Thread("default-stack")))
            assertEquals(
                "JVM must record OWNER_STACK_BYTES on handler.looper.thread",
                OWNER_STACK_BYTES,
                jvmRequestedStackSize(handler.looper.thread),
            )
            val ownerThread = thread as LooperThread
            assertSame(ownerThread.looper, handler.looper)
            val ran = owner.ask {
                Triple(Thread.currentThread(), Looper.myLooper(), android.os.Process.myTid())
            }
            assertSame(ownerThread, ran.first)
            assertSame(handler.looper, ran.second)
            assertEquals(ran.third, ownerThread.threadId)
            assertTrue(owner.drainStore(5000))
            assertTrue(ownerThread.quitSafely())
            ownerThread.join(5000)
            assertFalse(ownerThread.isAlive)
            assertEquals(-1, ownerThread.threadId)
            assertFalse(ownerThread.quitSafely())
            try {
                ownerThread.looper
                throw AssertionError("expected IllegalStateException after thread exit")
            } catch (e: IllegalStateException) {
                assertTrue(e.message!!.contains("has exited"))
            }
            val offLooper = runBounded("ask-after-exit") {
                assertNull(Looper.myLooper())
                owner.ask {}
            }
            assertTrue("expected IllegalStateException, got $offLooper", offLooper is IllegalStateException)
            val mainSync = runOnMainBounded("sync-after-exit") { owner.sync {} }
            assertTrue("expected IllegalStateException on main thread after exit, got $mainSync", mainSync is IllegalStateException)
            Exact.owner = owner
            assertNull(runOnMainBounded("drainStore-after-exit") { assertFalse(Exact.drainStore(30_000)) })
            assertNull(runOnMainBounded("answer-after-exit") { assertFalse(owner.answer(30_000) {}) })
            Exact.backHandoff = BackHandoff {}
            val handoffAsk = runOnMainBounded("ask-via-backHandoff-after-exit") { owner.ask {} }
            assertTrue("expected IllegalStateException through BackHandoff after exit, got $handoffAsk", handoffAsk is IllegalStateException)
            assertNull(runOnMainBounded("drainStore-via-backHandoff-after-exit") { assertFalse(Exact.drainStore(30_000)) })
            assertNull(runOnMainBounded("answer-via-backHandoff-after-exit") { assertFalse(owner.answer(30_000) {}) })
        } finally {
            Exact.backHandoff = previousHandoff
            Exact.owner = previousOwner
            handler.looper.quitSafely()
            thread.join(5000)
            assertFalse(thread.isAlive)
        }
    }

    @Test fun synchronousDispatchFailsFastWhenOwnerRejectsOrDiesMidWait() {
        val previousHandoff = Exact.backHandoff
        val previousOwner = Exact.owner
        // 1. Handler rejects posts while the owner thread is still alive and its looper is quitting.
        run {
            val owner = Owner(false, false, 0) { "0" }
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            val entered = CountDownLatch(1)
            val release = CountDownLatch(1)
            try {
                owner.tell {
                    entered.countDown()
                    release.await(30, TimeUnit.SECONDS)
                }
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                assertTrue(thread.quitSafely())
                assertTrue(thread.isAlive && !thread.ended)
                val offLooper = runBounded("ask-while-quitting", 2000L) {
                    assertNull(Looper.myLooper())
                    owner.ask {}
                }
                assertTrue("expected IllegalStateException, got $offLooper", offLooper is IllegalStateException)
                assertTrue("owner must still be alive when off-looper rejection arrives", thread.isAlive && !thread.ended)
                Exact.owner = owner
                val drainDirect = runOnMainBounded("drainStore-while-quitting", 2000L) {
                    assertFalse(Exact.drainStore(30_000))
                }
                assertNull("drainStore must return false while quitting, got $drainDirect", drainDirect)
                val answerDirect = runOnMainBounded("answer-while-quitting", 2000L) {
                    assertFalse(owner.answer(30_000) {})
                }
                assertNull("answer must return false while quitting, got $answerDirect", answerDirect)
                assertTrue("owner must still be alive after direct Boolean rejections", thread.isAlive && !thread.ended)
                Exact.backHandoff = BackHandoff {}
                val handoffAsk = runOnMainBounded("ask-via-backHandoff-while-quitting", 2000L) {
                    owner.ask {}
                }
                assertTrue("expected IllegalStateException via BackHandoff while quitting, got $handoffAsk", handoffAsk is IllegalStateException)
                assertTrue("owner must still be alive when BackHandoff rejection arrives", thread.isAlive && !thread.ended)
                val drainHandoff = runOnMainBounded("drainStore-via-backHandoff-while-quitting", 2000L) {
                    assertFalse(Exact.drainStore(30_000))
                }
                assertNull("drainStore via BackHandoff must return false while quitting, got $drainHandoff", drainHandoff)
                val answerHandoff = runOnMainBounded("answer-via-backHandoff-while-quitting", 2000L) {
                    assertFalse(owner.answer(30_000) {})
                }
                assertNull("answer via BackHandoff must return false while quitting, got $answerHandoff", answerHandoff)
                assertTrue("owner must still be alive after BackHandoff Boolean rejections", thread.isAlive && !thread.ended)
                assertTrue("waiters must be empty after rejections", ownerWaiters(owner).isEmpty())
            } finally {
                Exact.backHandoff = previousHandoff
                Exact.owner = previousOwner
                release.countDown()
                thread.quitSafely(); thread.join(5000)
                assertFalse(thread.isAlive)
            }
        }
        // 2. Timed-out BackHandoff waits deregister immediately while leaving queued key events eligible to run.
        run {
            val owner = Owner(false, false, 0) { "0" }
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            val entered = CountDownLatch(1)
            val release = CountDownLatch(1)
            val ran = CountDownLatch(2)
            try {
                owner.tell {
                    entered.countDown()
                    release.await(30, TimeUnit.SECONDS)
                }
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                Exact.backHandoff = BackHandoff {}
                assertFalse(owner.answer(0L) { ran.countDown() })
                assertFalse(owner.answer(0L) { ran.countDown() })
                assertEquals("owner should still be blocked before release", 2, ran.count)
                assertTrue("timed-out BackHandoff waits must not stay in Owner.waiters", ownerWaiters(owner).isEmpty())
                release.countDown()
                assertTrue("queued key events must remain eligible to run after timeout", ran.await(5, TimeUnit.SECONDS))
            } finally {
                Exact.backHandoff = previousHandoff
                release.countDown()
                thread.quitSafely(); thread.join(5000)
                assertFalse(thread.isAlive)
            }
        }
        // 3. Owner dies from an uncaught exception while synchronous calls are already queued.
        run {
            val owner = Owner(false, false, 0) { "0" }
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            val handler = Owner::class.java.getDeclaredField("handler").apply { isAccessible = true }.get(owner) as Handler
            thread.uncaughtExceptionHandler = Thread.UncaughtExceptionHandler { _, _ -> }
            val entered = CountDownLatch(1)
            val release = CountDownLatch(1)
            val askResult = java.util.concurrent.CompletableFuture<Throwable?>()
            val drainResult = java.util.concurrent.CompletableFuture<Any?>()
            val askWaiter = Thread({
                try { owner.ask {}; askResult.complete(null) } catch (e: Throwable) { askResult.complete(e) }
            }, "ask-mid-crash").apply { isDaemon = true }
            val drainWaiter = Thread({
                try { drainResult.complete(owner.drainStore(30_000)) } catch (e: Throwable) { drainResult.complete(e) }
            }, "drain-mid-crash").apply { isDaemon = true }
            try {
                owner.tell {
                    entered.countDown()
                    check(release.await(30, TimeUnit.SECONDS))
                    throw RuntimeException("owner crashed")
                }
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                askWaiter.start()
                drainWaiter.start()
                awaitOwnerWaitersQueued(
                    owner,
                    handler,
                    2,
                    listOf(askWaiter to { askResult.isDone }, drainWaiter to { drainResult.isDone }),
                )
                release.countDown()
                val thrown = try {
                    askResult.get(5, TimeUnit.SECONDS)
                } catch (e: java.util.concurrent.TimeoutException) {
                    throw AssertionError("ask waiter hung after owner crashed mid-wait", e)
                }
                assertTrue("expected IllegalStateException, got $thrown", thrown is IllegalStateException)
                val drained = try {
                    drainResult.get(5, TimeUnit.SECONDS)
                } catch (e: java.util.concurrent.TimeoutException) {
                    throw AssertionError("drainStore waiter hung after owner crashed mid-wait", e)
                }
                assertEquals("drainStore must return false when owner dies mid-wait", false, drained)
                thread.join(5000)
                assertFalse(thread.isAlive)
                assertTrue(ownerWaiters(owner).isEmpty())
                val afterCrash = runBounded("ask-after-crash") { owner.ask {} }
                assertTrue("expected IllegalStateException, got $afterCrash", afterCrash is IllegalStateException)
                assertNull(runOnMainBounded("drainStore-after-crash") { assertFalse(owner.drainStore(30_000)) })
                assertNull(runOnMainBounded("answer-after-crash") { assertFalse(owner.answer(30_000) {}) })
            } finally {
                release.countDown()
                thread.quitSafely(); thread.join(5000)
                askWaiter.join(5000)
                drainWaiter.join(5000)
                assertFalse(thread.isAlive)
            }
        }
        // 4. Owner dies from an uncaught exception while BackHandoff.awaitOwner is waiting on the main thread.
        run {
            val owner = Owner(false, false, 0) { "0" }
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            val handler = Owner::class.java.getDeclaredField("handler").apply { isAccessible = true }.get(owner) as Handler
            thread.uncaughtExceptionHandler = Thread.UncaughtExceptionHandler { _, _ -> }
            val entered = CountDownLatch(1)
            val release = CountDownLatch(1)
            val mainThread = Thread.currentThread()
            val done = java.util.concurrent.atomic.AtomicBoolean(false)
            val releaserError = java.util.concurrent.CompletableFuture<Throwable?>()
            val releaser = Thread({
                try {
                    awaitOwnerWaitersQueued(owner, handler, 1, listOf(mainThread to { done.get() }))
                    releaserError.complete(null)
                } catch (e: Throwable) {
                    releaserError.complete(e)
                } finally {
                    release.countDown()
                }
            }, "backHandoff-crash-releaser").apply { isDaemon = true }
            try {
                owner.tell {
                    entered.countDown()
                    check(release.await(30, TimeUnit.SECONDS))
                    throw RuntimeException("owner crashed")
                }
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                Exact.backHandoff = BackHandoff {}
                releaser.start()
                val thrown = runOnMainBounded("ask-via-backHandoff-mid-crash", 5000L) {
                    try { owner.ask {} } finally { done.set(true) }
                }
                assertNull("releaser failed: ${releaserError.get(5, TimeUnit.SECONDS)}", releaserError.get(5, TimeUnit.SECONDS))
                assertTrue("expected IllegalStateException via BackHandoff mid-crash, got $thrown", thrown is IllegalStateException)
                thread.join(5000)
                assertFalse(thread.isAlive)
                assertTrue(ownerWaiters(owner).isEmpty())
            } finally {
                Exact.backHandoff = previousHandoff
                release.countDown()
                thread.quitSafely(); thread.join(5000)
                releaser.join(5000)
                assertFalse(thread.isAlive)
            }
        }
    }

    @Test fun looperThreadThatDiesBeforePreparingLooperFailsFastWithoutHanging() {
        var ended = false
        val preparing = CountDownLatch(1)
        val allowFail = CountDownLatch(1)
        val failed = object : LooperThread("exact-die", 0, OWNER_STACK_BYTES, onEnd = { ended = true }) {
            override fun prepareLooper() {
                preparing.countDown()
                check(allowFail.await(30, TimeUnit.SECONDS))
                throw IllegalStateException("prepare failed")
            }
        }
        failed.uncaughtExceptionHandler = Thread.UncaughtExceptionHandler { _, _ -> }
        val waiterStarted = CountDownLatch(1)
        val looperResult = java.util.concurrent.CompletableFuture<Throwable?>()
        val waiter = Thread({
            waiterStarted.countDown()
            try { failed.looper; looperResult.complete(null) } catch (e: Throwable) { looperResult.complete(e) }
        }, "looper-startup-waiter").apply { isDaemon = true }
        try {
            assertFalse(failed.quitSafely())
            try {
                failed.looper
                throw AssertionError("expected IllegalStateException before start")
            } catch (e: IllegalStateException) {
                assertTrue(e.message!!.contains("has not been started"))
            }
            failed.start()
            assertTrue(preparing.await(5, TimeUnit.SECONDS))
            waiter.start()
            assertTrue(waiterStarted.await(5, TimeUnit.SECONDS))
            val parkDeadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
            var parkedOnLatch = false
            while (!looperResult.isDone && System.nanoTime() < parkDeadline) {
                if (waiter.state == Thread.State.WAITING &&
                    java.util.concurrent.locks.LockSupport.getBlocker(waiter)?.javaClass?.enclosingClass == CountDownLatch::class.java &&
                    waiter.stackTrace.any { it.className == LooperThread::class.java.name && it.methodName == "awaitLooper" }
                ) {
                    parkedOnLatch = true
                    break
                }
                Thread.sleep(5)
            }
            assertTrue("waiter did not reach LooperThread.ready latch before timeout (state=${waiter.state})", parkedOnLatch)
            assertFalse("looper must not be returned before prepareLooper finishes", looperResult.isDone)
            allowFail.countDown()
            failed.join(5000)
            assertFalse(failed.isAlive)
            val thrown = try {
                looperResult.get(5, TimeUnit.SECONDS)
            } catch (e: java.util.concurrent.TimeoutException) {
                throw AssertionError("looper lookup hung after thread died during startup", e)
            }
            assertTrue("expected IllegalStateException, got $thrown", thrown is IllegalStateException)
            assertTrue(thrown!!.message!!.contains("died before preparing its looper"))
            waiter.join(5000)
            assertFalse(waiter.isAlive)
            assertTrue(ended)
            assertEquals(-1, failed.threadId)
            val quitThrown = runBounded("quit-after-failed-start") { assertFalse(failed.quitSafely()) }
            assertNull("unexpected failure in quitSafely: $quitThrown", quitThrown)
        } finally {
            allowFail.countDown()
            failed.join(5000)
            waiter.join(5000)
        }
    }

}
