package dev.exact.canvas

import android.view.MotionEvent
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.LooperMode

/**
 * The touches and hovers [Owner] queues for exact2's thread, as that thread tells them to exact2: in the order the main
 * thread sent them, with a primary move joining only the batch directly before it, every point told once, and a run
 * of hovers told as each time the pointer came and left, at its latest point.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [OwnerTouchTest.Host::class])
@LooperMode(LooperMode.Mode.PAUSED)
class OwnerTouchTest {
    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            /** What exact2 heard, in order: "<source> <action> <x>", "hover <x>", "hover left" or "key <code>". */
            val told: MutableList<String> = java.util.Collections.synchronizedList(ArrayList())
            /** Every touch's `(action, x, crossing)` in order. */
            val crossings: MutableList<String> = java.util.Collections.synchronizedList(ArrayList())
            /** Run on exact2's thread as it hears each touch, before recording it. */
            @Volatile var hearing: ((Int) -> Unit)? = null
            @JvmStatic @Implementation fun __staticInitializer__() {}
            @JvmStatic @Implementation fun touch(action: Int, x: Float, y: Float, tool: Int, at: Long, crossing: Int): IntArray? {
                hearing?.invoke(action)
                told.add("touch $action ${x.toInt()}")
                crossings.add("touch $action ${x.toInt()} c=$crossing")
                return null
            }
            @JvmStatic @Implementation fun finger(action: Int, id: Int, x: Float, y: Float, tool: Int, at: Long, peer: Int, peerX: Float, peerY: Float) {
                told.add("finger $action ${x.toInt()}")
            }
            @JvmStatic @Implementation fun hover(x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
                told.add(if (left) "hover left" else "hover ${x.toInt()}")
            }
            @JvmStatic @Implementation fun bar(which: Int, what: Int, x: Float, y: Float, tool: Int) {
                told.add("bar $what ${x.toInt()}")
            }
            @JvmStatic @Implementation fun surface(serial: Int, what: Int, x: Float, y: Float, tool: Int) {
                told.add("surface $what ${x.toInt()}")
            }
            /** What exact2 heard last when it decides what a pair is ([Native.paired]). */
            var deciding: String? = null
            @JvmStatic @Implementation fun paired(): IntArray? =
                if (told.lastOrNull() != deciding) null else { deciding = null; intArrayOf(1) }
            @JvmStatic @Implementation fun touching(on: Boolean, tool: Int) = false
            @JvmStatic @Implementation fun key(code: Int, backspace: Boolean) { told.add("key $code") }
            @JvmStatic @Implementation fun hintSession(tids: IntArray, targetNs: Long) = false
            @JvmStatic @Implementation fun background(applying: Boolean) = -1.0
            @JvmStatic @Implementation fun nextDue() = -1.0
            @JvmStatic @Implementation fun requests(): IntArray? = null
        }
    }

    private lateinit var owner: Owner
    private val busy = CountDownLatch(1)

    @Before fun setUp() {
        Host.told.clear()
        Host.crossings.clear()
        Host.hearing = null
        Host.deciding = null
        owner = Owner(false, false, 0) { null }
        // exact2's thread is busy until the test has sent what it queues.
        owner.tell { check(busy.await(5, TimeUnit.SECONDS)) }
    }

    @After fun tearDown() { busy.countDown(); Exact.owner = null }

    private fun touch(action: Int, x: Int, history: MotionEvent? = null, paired: Paired? = null) =
        owner.touch(action, x.toFloat(), 0f, 1, 0L, x.toLong(), history, null, paired)

    private fun finger(action: Int, x: Int) = owner.finger(action, 1, x.toFloat(), 0f, 1, x.toLong(), -1, 0f, 0f, 0L)

    private fun hover(x: Int, left: Boolean = false) = owner.hover(x.toFloat(), 0f, false, left)

    /** A move to [x] whose batch carries the earlier points [earlier]. */
    private fun moveWith(x: Int, vararg earlier: Int): MotionEvent {
        val e = MotionEvent.obtain(0, 0, MotionEvent.ACTION_MOVE, earlier[0].toFloat(), 0f, 0)
        for (h in earlier.drop(1)) e.addBatch(0, h.toFloat(), 0f, 1f, 1f, 0)
        e.addBatch(0, x.toFloat(), 0f, 1f, 1f, 0)
        return e
    }

    private fun heard(): List<String> {
        busy.countDown()
        owner.sync(publish = false) {}
        return Host.told.toList()
    }

    @Test fun movesQueuedTogetherAreOneMoveAfterTheirSamples() {
        touch(0, 0)
        touch(2, 3, moveWith(3, 1, 2))
        touch(2, 4)
        touch(1, 5)
        assertEquals(listOf("touch 0 0", "touch 5 1", "touch 5 2", "touch 5 3", "touch 2 4", "touch 1 5"), heard())
    }

    @Test fun aMoveDoesNotJoinABatchQueuedBeforeAnotherFingersEvent() {
        touch(2, 1)
        finger(0, 50)
        touch(2, 2)
        finger(1, 50)
        touch(2, 3)
        assertEquals(listOf("touch 2 1", "finger 0 50", "touch 2 2", "finger 1 50", "touch 2 3"), heard())
    }

    /** A pointer that came over the view and left it, or left and came back, while exact2's thread was busy is heard
     * doing so, at the latest point of each stay: what it passed over hears it enter and leave. */
    @Test fun hoversQueuedTogetherAreEachComingAndLeavingInOrderWithTouches() {
        hover(1); hover(2)
        hover(3, left = true); hover(4); hover(5)
        touch(0, 6)
        hover(7); hover(8, left = true)
        touch(1, 9)
        hover(10, left = true); hover(11)
        assertEquals(listOf("hover 2", "hover left", "hover 5", "touch 0 6", "hover 7", "hover left", "touch 1 9",
            "hover left", "hover 11"), heard())
    }

    /** A key queued between two hovers, or two moves, is heard between them: its handler reads what the pointer hovered
     * as it was pressed. */
    @Test fun aKeyClosesTheHoversAndMovesQueuedBeforeIt() {
        Exact.owner = owner
        hover(1); Exact.key(66, false); hover(2)
        touch(2, 3); Exact.key(67, false); touch(2, 4)
        assertEquals(listOf("hover 1", "key 66", "hover 2", "touch 2 3", "key 67", "touch 2 4"), heard())
    }

    /** However often the pointer comes and goes while exact2's thread is busy, the last four of its stays are heard. */
    @Test fun aBusyThreadHearsTheLastStaysOfAPointerThatCameAndWentOften() {
        for (stay in 1..6) { hover(stay * 10); hover(stay * 10 + 1); hover(0, left = true) }
        assertEquals((3..6).flatMap { listOf("hover ${it * 10 + 1}", "hover left") }, heard())
    }

    @Test fun aMoveAfterAPressIsToldAfterIt() {
        touch(0, 0)
        touch(2, 1)
        assertEquals(listOf("touch 0 0", "touch 2 1"), heard())
    }

    @Test fun penHoverKeepsOnlyTheLatestMoveBeforeEachContactBoundary() {
        fun penHover(x: Int, left: Boolean = false) = owner.hover(x.toFloat(), 0f, true, left, x.toLong())
        penHover(0)
        for (x in 1..100) penHover(x)
        penHover(100, left = true)
        finger(0, 100)
        finger(1, 100)
        penHover(100)
        penHover(101)
        penHover(102)
        touch(0, 103)
        assertEquals(listOf("hover 100", "hover left", "finger 0 100", "finger 1 100",
            "hover 102", "touch 0 103"), heard())
    }

    @Test fun barAndSurfaceEventsCloseThePendingHoverBatch() {
        fun penHover(x: Int) = owner.hover(x.toFloat(), 0f, true, false, x.toLong())
        val previous = Exact.owner
        Exact.owner = owner
        try {
            penHover(5)
            Exact.bar(1, 0, 10f, 0f)
            Exact.bar(1, 1, 10f, 0f)
            penHover(20)
            Exact.surface(1, 0, 30f, 0f)
            Exact.surface(1, 1, 30f, 0f)
            penHover(40)
            assertEquals(listOf("hover 5", "bar 0 10", "bar 1 10", "hover 20",
                "surface 0 30", "surface 1 30", "hover 40"), heard())
        } finally {
            Exact.owner = previous
        }
    }

    /** exact2's word for a pair goes where the move that sent the point it came after asked, with that point's sample,
     * though the move joined a batch queued before it. */
    @Test fun aPairsWordNamesThePointItCameAfter() {
        Host.deciding = "touch 5 3"
        val got = ArrayList<String>()
        touch(2, 2, moveWith(2, 1)) { h, w, _ -> got.add("first $h ${w[0]}") }
        touch(2, 4, moveWith(4, 3)) { h, w, _ -> got.add("second $h ${w[0]}") }
        assertEquals(listOf("touch 5 1", "touch 5 2", "touch 5 3", "touch 2 4"), heard())
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(listOf("second 0 1"), got)
    }

    /** Moves the main thread sends while exact2's thread tells a batch form the next batch, each point told once. */
    @Test fun movesSentWhileABatchIsToldFormTheNext() {
        val telling = CountDownLatch(1)
        val sent = CountDownLatch(1)
        Host.hearing = { action ->
            if (action == 2 && telling.count > 0) { telling.countDown(); check(sent.await(5, TimeUnit.SECONDS)) }
        }
        touch(2, 1)
        busy.countDown()
        assertTrue(telling.await(5, TimeUnit.SECONDS))
        touch(2, 4, moveWith(4, 2, 3))
        touch(2, 5)
        sent.countDown()
        assertEquals(listOf("touch 2 1", "touch 5 2", "touch 5 3", "touch 5 4", "touch 2 5"), heard())
    }

    @Test fun liftForwardsCrossingToItsHistoricalSampleOrToTheLift() {
        val withHistory = MotionEvent.obtain(0, 0, MotionEvent.ACTION_UP, 10f, 0f, 0).apply {
            addBatch(10, 40f, 0f, 1f, 1f, 0)
            addBatch(20, 70f, 0f, 1f, 1f, 0)
        }
        owner.touch(0, 0f, 0f, 1, 0L, 0L, null)
        owner.touch(1, 70f, 0f, 1, 0L, 20L, withHistory, crossing = 1, crossingSample = 1)
        owner.touch(0, 0f, 0f, 1, 0L, 30L, null)
        owner.touch(1, 80f, 0f, 1, 0L, 40L, null, crossing = 2, crossingSample = 0)
        heard()
        assertEquals(
            listOf(
                "touch 0 0 c=0",
                "touch 5 10 c=0",
                "touch 5 40 c=1",
                "touch 1 70 c=0",
                "touch 0 0 c=0",
                "touch 1 80 c=2",
            ),
            Host.crossings.toList(),
        )
    }
}
