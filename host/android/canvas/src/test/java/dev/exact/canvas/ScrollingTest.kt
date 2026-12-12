package dev.exact.canvas

import android.app.Activity
import android.view.MotionEvent
import android.widget.FrameLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScrollingTest {
    private class Fixture(val axis: Int) {
        val activity = Robolectric.buildActivity(Activity::class.java).get()
        val view = ExactView(activity, false) {}
        val parent = FrameLayout(activity).also { it.addView(view) }
        val scrolling = Scrolling(view)
        val scrollers = Scrolling::class.java.getDeclaredField("scrollers").apply { isAccessible = true }
        val indicate = Scrolling::class.java.getDeclaredMethod("indicate", Scrolling.Scroller::class.java).apply { isAccessible = true }
        fun scroller() = (scrollers.get(scrolling) as Map<*, *>)[1] as Scrolling.Scroller
        fun told(flags: Int, minX: Float = 0f, minY: Float = 0f, maxX: Float = 500f, maxY: Float = 500f) =
            scrolling.told(intArrayOf(1f.toBits(), 1, flags, 0, 0, 0, 0, 0, maxX.toBits(), maxY.toBits(), minX.toBits(), minY.toBits()))
        fun down() {
            val e = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 100f, 100f, 0)
            scrolling.touch(e); e.recycle()
        }
        fun reply(policy: Int) = intArrayOf(0, 1, 0, 1, axis or policy, 0, 0, 0,
            500f.toBits(), 500f.toBits(), 0, 0, 200f.toBits(), 200f.toBits())
        fun under(reply: IntArray) = scrolling.under(scrolling.serial, reply)
        fun indicate() = indicate.invoke(scrolling, scroller())
    }

    @Test fun aClaimsRecordMovesAVisibleIndicatorWithItsPort() {
        // A statement whose claim's record gives the port 30 pixels lower and 150 tall, with no move of its own: the
        // indicator already shown takes the new port
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2); f.indicate()
        val bar = f.scroller().bar!!
        assertEquals(200, bar.height)
        f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024, 0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0,
            0, 0, 0, 30f.toBits(), 200f.toBits(), 150f.toBits()))
        assertSame(bar, f.scroller().bar)
        assertEquals(150, bar.height)
        assertEquals(f.view.top + 30f, bar.translationY)
        // A record that keeps the port but moves the range and the offset, under a new revision, sets them as stated
        f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024, 1, 0, 40f.toBits(), 0, 40f.toBits(), 500f.toBits(), 600f.toBits(), 0, 0,
            0, 0, 0, 30f.toBits(), 200f.toBits(), 150f.toBits()))
        assertEquals(750, bar.rangeY)
        assertEquals(150, bar.extentY)
        assertEquals(40, bar.atY)
        // Travel the thumb showed ahead of a statement, which a new revision drops with the same port, range and
        // offset: the thumb goes back to the stated offset
        f.scroller().pendY = 20f
        f.indicate()
        assertEquals(60, bar.atY)
        f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024, 2, 0, 40f.toBits(), 0, 40f.toBits(), 500f.toBits(), 600f.toBits(), 0, 0,
            0, 0, 0, 30f.toBits(), 200f.toBits(), 150f.toBits()))
        assertEquals(40, bar.atY)
    }

    @Test fun aHitReplyReadBeforeAReleaseKeepsTheReleasedPort() {
        // A claim's record at publication 1, its release at 2 with the port as laid out: a hit reply read at 1 keeps
        // the released port, as does an ordinary statement after it
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2)
        fun record(top: Float, height: Float, publication: Long) = f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024,
            0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0, 0, 0, 0, top.toBits(), 200f.toBits(), height.toBits()), publication)
        record(30f, 150f, 1L)
        record(50f, 100f, 2L)
        val reply = f.reply(0)
        f.scrolling.replied(reply, 1L)
        f.down(); f.under(reply)
        assertEquals(50f, f.scroller().port.top)
        f.told(2)
        assertEquals(50f, f.scroller().port.top)
        assertEquals(100f, f.scroller().port.height())
    }

    @Test fun aReleaseTakenAfterANewerHitReplyKeepsTheReplysPort() {
        // A claim's record at publication 1; a hit reply read after publication 3, which put the port at 80, comes
        // before the release at 2 is taken: neither the release nor a record of 3 replaces the reply's port, and a
        // record of 4 does
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2)
        fun record(top: Float, publication: Long) = f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024,
            0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0, 0, 0, 0, top.toBits(), 200f.toBits(), 100f.toBits()), publication)
        record(30f, 1L)
        val reply = f.reply(0).also { it[11] = 80f.toBits() }
        f.scrolling.replied(reply, 3L)
        f.down(); f.under(reply)
        assertEquals(80f, f.scroller().port.top)
        record(50f, 2L)
        assertEquals(80f, f.scroller().port.top)
        record(60f, 3L)
        assertEquals(80f, f.scroller().port.top)
        record(70f, 4L)
        assertEquals(70f, f.scroller().port.top)
    }

    @Test fun aRecordRedrawsAnIndicatorItRefitsInPlace() {
        // A drawn indicator whose thumb showed travel ahead of a statement; a record with the same port drops that
        // travel: the indicator is to be drawn again, where nothing else would redraw it before it fades
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2)
        fun record(rev: Int) = f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024, rev, 0, 40f.toBits(), 0, 40f.toBits(),
            500f.toBits(), 600f.toBits(), 0, 0, 0, 0, 0, 30f.toBits(), 200f.toBits(), 150f.toBits()))
        record(0)
        f.scroller().pendY = 20f
        f.indicate()
        val bar = f.scroller().bar!!
        assertEquals(60, bar.atY)
        bar.draw(android.graphics.Canvas(android.graphics.Bitmap.createBitmap(bar.width, bar.height, android.graphics.Bitmap.Config.ARGB_8888)))
        assertFalse(bar.isDirty)
        record(1)
        assertEquals(40, bar.atY)
        assertTrue(bar.isDirty)
    }

    @Test fun aRecordThatClipsThePortToNothingClearsItsIndicator() {
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2); f.indicate()
        assertNotNull(f.scroller().bar)
        f.scrolling.told(intArrayOf(1f.toBits(), 1, 2 or 1024, 0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0,
            0, 0, 0, 30f.toBits(), 200f.toBits(), 0))
        assertNull(f.scroller().bar)
    }

    @Test fun hitPolicyIsAFallbackUntilStatementsArrive() {
        for (axis in listOf(1, 2)) {
            val f = Fixture(axis)
            f.down()
            f.under(f.reply(0))
            f.indicate()
            assertNotNull(f.scroller().bar?.parent)
            f.down()
            f.under(f.reply(8))
            assertNull("none in a hit reply removes an indicator before any statement", f.scroller().bar)
            f.indicate()
            assertEquals(1, f.parent.childCount)
            f.told(axis)
            f.indicate()
            assertNotNull(f.scroller().bar?.parent)
            f.told(axis or 8)
            assertNull("a live none removes the existing indicator", f.scroller().bar)
            f.told(axis)
            f.indicate()
            assertNotNull(f.scroller().bar?.parent)
        }
    }

    @Test fun retiringAVisibleScrollbarKeepsTheRootsChildrenInPlace() {
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2); f.indicate()
        val bar = requireNotNull(f.scroller().bar)
        assertNotNull(bar.parent)
        assertEquals(200, bar.height)
        assertEquals(1, f.parent.childCount)
        f.scrolling.told(intArrayOf(1f.toBits()))
        assertNull(bar.parent)
        assertSame(f.view, f.parent.getChildAt(0))
    }

    @Test fun anOldAutoReplyCannotOverrideANewerNoneStatement() = oldReply(0, 8)

    @Test fun anOldNoneReplyCannotOverrideANewerAutoStatement() = oldReply(8, 0)

    @Test fun anOldHitReplyCannotRestoreAGroupClearedByAStatement() {
        val f = Fixture(2)
        f.told(2 or 4)
        f.down()
        val old = f.reply(4)
        f.told(2)
        f.under(old)
        assertFalse(f.scroller().node)
    }

    private fun oldReply(oldPolicy: Int, newPolicy: Int) {
        for (axis in listOf(1, 2)) {
            val f = Fixture(axis)
            f.told(axis or oldPolicy)
            f.down()
            val old = f.reply(oldPolicy)
            f.told(axis or newPolicy)
            f.under(old)
            f.indicate()
            assertEquals("the statement's policy survives an older hit reply", newPolicy != 0, f.scroller().barless)
            assertEquals(newPolicy == 0, f.scroller().bar?.parent != null)
        }
    }

    /** LLP 1123 D14: a claimed scroller's statement carries its claim's record. At 2 pixels a point, 100 points down
     * under a top reach of 40 and inset of 100, its content is painted 60 short of its offset, at 80 pixels, which is
     * where the reader places its rows, so they do not move as it takes them; its reached port is the record's; and the
     * scroller stated after it is read past the record. */
    @Test fun aClaimedScrollersRecordPlacesItsRowsAndPort() {
        val f = Fixture(2)
        val claimed = 2 or 4 or Scrolling.CLAIMED_FLAG
        f.scrolling.told(intArrayOf(2f.toBits(),
            1, claimed, 0, 0, 100f.toBits(), 0, 80f.toBits(), 0, 900f.toBits(), 0, 0, 0, (-60f).toBits(), 0, 0, 400f.toBits(), 800f.toBits(),
            2, 2, 0, 0, 30f.toBits(), 0, 60f.toBits(), 0, 500f.toBits(), 0, 0))
        val s = f.scroller()
        s.own = true
        assertEquals(0f, f.scrolling.shift(1)!!, 0f)
        assertEquals(-60f, s.claimY, 0f)
        assertEquals(android.graphics.RectF(0f, 0f, 400f, 800f), s.port)
        val other = (f.scrollers.get(f.scrolling) as Map<*, *>)[2] as Scrolling.Scroller
        assertEquals(30f, other.pointsY, 0f)
        assertEquals(0f, other.claimY, 0f)
        // Stated again without its claim, it is placed at its offset
        f.scrolling.told(intArrayOf(2f.toBits(), 1, 2 or 4, 0, 0, 100f.toBits(), 0, 200f.toBits(), 0, 900f.toBits(), 0, 0))
        assertEquals(0f, f.scrolling.shift(1)!!, 0f)
        assertEquals(0f, s.claimY, 0f)
    }

    @Test fun aLayoutSnapAndItsRecordingArriveInTheSameStatement() {
        val f = Fixture(1)
        f.told(1)
        val s = f.scroller()
        s.own = true
        s.pendX = 3f
        f.view.deviceScale = 2f
        // The second landscape page moves to 411 points when the new range ends at 822.
        f.scrolling.told(intArrayOf(2f.toBits(), 1, 1, 1, 411f.toBits(), 0, 822f.toBits(), 0, 822f.toBits(), 0, 0, 0))
        assertEquals(822f, s.at(true), 0f)
        assertEquals(s.drawnX, s.at(true), 0f)
        assertEquals(1644f, s.end(true), 0f)
    }

    @Test fun aTouchsAnswerTellsEachScrollersSnap() {
        val f = Fixture(1)
        f.down()
        val module = IntArray(13)
        // Sideways, mandatory: a 200 snapport, two areas, the second an `always` one; nothing up and down.
        val snap = intArrayOf(1 or 4, 200f.toBits(), 2, 0, 0, 0, 300f.toBits(), 300f.toBits(), 1, 0, 0)
        f.under(f.reply(0) + module + snap)
        val s = f.scroller()
        assertTrue(s.snapMandatory)
        assertEquals(200f, s.snapPort[0], 0f)
        assertArrayEquals(floatArrayOf(0f, 0f, 300f, 300f), s.snaps[0], 0f)
        assertArrayEquals(booleanArrayOf(false, true), s.stops[0])
        assertEquals(0f, s.snapPort[1], 0f)
        assertEquals(0, s.snaps[1].size)
    }

    @Test fun aSnapRestsAtTheNearestPositionShortOfAnAlwaysOne() {
        val snaps = floatArrayOf(0f, 0f, 250f, 250f, 550f, 550f, 800f, 800f)
        val normal = BooleanArray(4)
        assertEquals(550f, snapRest(snaps, normal, 600f, 250f, 250f, 0, true, 400f)!!, 0f)
        assertEquals("the smaller of two as near", 250f, snapRest(snaps, normal, 400f, 250f, 250f, 0, true, 400f)!!, 0f)
        val always = booleanArrayOf(true, true, true, true)
        assertEquals("not past the next `always` position", 550f, snapRest(snaps, always, 780f, 250f, 250f, 0, true, 400f)!!, 0f)
        assertEquals("nor the previous one going back", 250f, snapRest(snaps, always, 10f, 550f, 550f, 0, true, 400f)!!, 0f)
        assertEquals(800f, snapRest(snaps, booleanArrayOf(false, false, false, true), 780f, 250f, 250f, 0, true, 400f)!!, 0f)
        // An area longer than the snapport rests anywhere it covers it, and an `always` one is left at its end.
        val long = floatArrayOf(0f, 0f, 300f, 900f, 1200f, 1200f)
        assertEquals(640f, snapRest(long, BooleanArray(3), 640f, 400f, 400f, 0, true, 400f)!!, 0f)
        assertEquals(900f, snapRest(long, booleanArrayOf(false, true, false), 1150f, 400f, 400f, 0, true, 400f)!!, 0f)
        // `proximity`: only within a third of the snapport of where it would rest.
        assertEquals(250f, snapRest(snaps, normal, 380f, 250f, 250f, 0, false, 400f)!!, 0f)
        assertNull(snapRest(snaps, normal, 400f, 250f, 250f, 0, false, 400f))
        assertNull(snapRest(FloatArray(0), BooleanArray(0), 400f, 250f, 250f, 0, true, 400f))
    }

    @Test fun aFlingReachesAtLeastTheNextPositionFromWhereItsDragBegan() {
        val snaps = floatArrayOf(0f, 0f, 300f, 300f, 600f, 600f, 900f, 900f)
        val normal = BooleanArray(4)
        // A short quick fling projected under half a card: on to the next card, not back.
        assertEquals(300f, snapRest(snaps, normal, 120f, 80f, 0f, 1, true, 300f)!!, 0f)
        assertEquals(0f, snapRest(snaps, normal, 120f, 80f, 0f, 0, true, 300f)!!, 0f)
        // Counted from where the drag began: a drag that already passed a card adds none.
        assertEquals(300f, snapRest(snaps, normal, 420f, 400f, 0f, 1, true, 300f)!!, 0f)
        // Back the other way, and a long fling still rests where it projects.
        assertEquals(300f, snapRest(snaps, normal, 560f, 580f, 600f, -1, true, 300f)!!, 0f)
        assertEquals(900f, snapRest(snaps, normal, 1500f, 80f, 0f, 1, true, 300f)!!, 0f)
        // `always` still holds a long one at the next card.
        assertEquals(300f, snapRest(snaps, BooleanArray(4) { true }, 1500f, 80f, 0f, 1, true, 300f)!!, 0f)
    }

    @Test fun aListsAreasAroundTheProjectionJoinThoseTheTouchTold() {
        val s = Scrolling.Scroller(1)
        s.snaps[0] = floatArrayOf(0f, 0f, 300f, 300f, 600f, 600f, 900f, 900f)
        s.stops[0] = BooleanArray(4)
        // Past the areas the touch told, the last of them is the nearest: behind the projection.
        assertEquals(900f, snapRest(s.snaps[0], s.stops[0], 6100f, 800f, 800f, 1, true, 300f)!!, 0f)
        val b = { v: Float -> v.toBits() }
        mergeSnaps(s, 0, intArrayOf(2, b(6000f), b(6000f), 0, b(6300f), b(6300f), 0))
        assertEquals(6000f, snapRest(s.snaps[0], s.stops[0], 6100f, 800f, 800f, 1, true, 300f)!!, 0f)
        // And an `always` row on the way, which the answer names too, holds it.
        mergeSnaps(s, 0, intArrayOf(1, b(3000f), b(3000f), 1))
        assertEquals(3000f, snapRest(s.snaps[0], s.stops[0], 6100f, 800f, 800f, 1, true, 300f)!!, 0f)
        mergeSnaps(s, 0, intArrayOf(0))
        assertEquals(7, s.stops[0].size)
    }

    /** A list's release, sideways from [at] at [v] px/s, with the snap the touch told; what it asked for comes back. */
    private class ListRelease(mandatory: Boolean, val at: Float = 300f) {
        val f = Fixture(1)
        val field = { name: String -> Scrolling::class.java.getDeclaredField(name).apply { isAccessible = true } }
        val s: Scrolling.Scroller
        var asked: Pair<Float, (IntArray) -> Unit>? = null
        init {
            f.told(1)
            s = f.scroller()
            s.maxX = 100000f; s.nowX = at
            s.snapList = true; s.snapMandatory = mandatory; s.snapPort[0] = 300f
            s.snaps[0] = floatArrayOf(0f, 0f, 300f, 300f, 600f, 600f); s.stops[0] = BooleanArray(3)
            field("active").set(f.scrolling, listOf(s))
            field("sideways").setBoolean(f.scrolling, true)
            field("dragFrom").setFloat(f.scrolling, at)
            f.scrolling.snapsAround = { _, _, _, projected, then -> asked = projected to then }
        }
        val mode get() = field("mode").getInt(f.scrolling)
        fun snap(v: Float) = Scrolling::class.java.getDeclaredMethod("snap", Float::class.java).apply { isAccessible = true }
            .invoke(f.scrolling, v) as Float?
        /** The list's areas around the projection, at [positions]. */
        fun answer(vararg positions: Float) {
            val b = { v: Float -> v.toBits() }
            asked!!.second(intArrayOf(positions.size) + positions.flatMap { listOf(b(it), b(it), 0) })
        }
    }

    @Test fun aProximityListFlungPastItsToldAreasAsksForThoseAroundTheProjection() {
        val r = ListRelease(mandatory = false)
        assertNull("nothing told is near: the fling is the platform's", r.snap(8000f))
        val projected = r.asked!!.first
        assertTrue(projected > 1000f)
        // The fling that release starts is under way when the answer comes: one near its projection takes it.
        r.field("mode").setInt(r.f.scrolling, 4)
        r.answer(projected + 40f)
        val fling = r.field("fling").get(r.f.scrolling) as android.widget.OverScroller
        assertEquals((projected + 40f - r.at).toInt().toFloat(), fling.finalX.toFloat(), 1f)
    }

    @Test fun aReleaseNamesItsSnapAreaEvenWhenTheNewRangeEndsBeforeIt() {
        val r = ListRelease(mandatory = true)
        r.s.maxX = 500f
        assertEquals(600f, r.snap(8000f)!!, 0f)
        val fling = r.field("fling").get(r.f.scrolling) as android.widget.OverScroller
        assertEquals(200, fling.finalX)
    }

    @Test fun anAnswerForAListTheAppScrolledSinceIsDropped() {
        val r = ListRelease(mandatory = true)
        assertNotNull(r.snap(8000f))
        // The app scrolls the list (a new revision): the settle ends, and the late answer moves nothing.
        r.f.scrolling.told(intArrayOf(1f.toBits(), 1, 1, 1, 0, 0, 0, 0, 100000f.toBits(), 500f.toBits(), 0, 0))
        assertEquals(0, r.mode)
        r.answer(r.asked!!.first)
        assertEquals("idle", 0, r.mode)
    }

    @Test fun aFingerThatCatchesAFlingBeginsItsDragWhereItCaughtIt() {
        val f = Fixture(1)
        f.told(1)
        f.down()
        f.under(f.reply(0))
        val s = f.scroller()
        val field = { name: String -> Scrolling::class.java.getDeclaredField(name).apply { isAccessible = true } }
        // A fling of the last gesture, which began its drag at 0, has carried the scroller to 450.
        field("mode").setInt(f.scrolling, 4)
        field("active").set(f.scrolling, listOf(s))
        field("sideways").setBoolean(f.scrolling, true)
        field("dragFrom").setFloat(f.scrolling, 0f)
        s.nowX = 450f
        val e = MotionEvent.obtain(0, 10, MotionEvent.ACTION_DOWN, 100f, 100f, 0)
        assertTrue("the catch takes the touch", f.scrolling.touch(e)); e.recycle()
        assertEquals("dragging", 3, field("mode").getInt(f.scrolling))
        assertEquals("the next flick counts from where it was caught", 450f, field("dragFrom").getFloat(f.scrolling), 0f)
    }

    @Test fun rtlNegativeHorizontalOverflowSnapsAndPositionsScrollbar() {
        val f = Fixture(1)
        f.told(1, minX = -400f, maxX = 0f, maxY = 0f)
        f.down()
        f.under(f.reply(0))
        val s = f.scroller()
        assertEquals(-400f, s.minX, 0f)
        assertEquals(0f, s.maxX, 0f)
        val field = { name: String -> Scrolling::class.java.getDeclaredField(name).apply { isAccessible = true } }
        val snap = Scrolling::class.java.getDeclaredMethod("snap", Float::class.java).apply { isAccessible = true }
        field("active").set(f.scrolling, listOf(s))
        field("sideways").setBoolean(f.scrolling, true)
        field("mode").setInt(f.scrolling, Scrolling.DRAGGING)
        // Starting at 0 (right edge), indicator thumb sits at the right end (400 in 600 range).
        f.indicate()
        val bar = requireNotNull(s.bar)
        assertEquals(600, bar.rangeX)
        assertEquals(400, bar.atX)
        // Negative RTL offset maps leftward inside the scrollbar range.
        s.nowX = -120f
        f.indicate()
        assertEquals(280, bar.atX)
        // Flinging leftward from 0 snaps into negative RTL snap points (does not bail at at <= 0).
        s.nowX = 0f; s.pendX = 0f
        s.snapMandatory = true; s.snapPort[0] = 200f
        s.snaps[0] = floatArrayOf(-400f, -400f, -200f, -200f, 0f, 0f)
        s.stops[0] = BooleanArray(3)
        field("dragFrom").setFloat(f.scrolling, 0f)
        val target = snap.invoke(f.scrolling, -2000f) as Float?
        assertNotNull("RTL negative fling must snap", target)
        assertTrue("target is negative: $target", target!! < 0f)
    }

    @Test fun columnReverseNegativeVerticalOverflowPositionsScrollbarAndSnaps() {
        val f = Fixture(2)
        f.told(2, minY = -400f, maxX = 0f, maxY = 0f)
        f.down()
        f.under(f.reply(0))
        val s = f.scroller()
        assertEquals(-400f, s.minY, 0f)
        assertEquals(0f, s.maxY, 0f)
        // Starting at 0 (bottom / newest), indicator sits at the bottom (400 in 600 range).
        f.indicate()
        val bar = requireNotNull(s.bar)
        assertEquals(600, bar.rangeY)
        assertEquals(400, bar.atY)
        // Scrolling up into negative offsets moves the thumb toward the top.
        s.nowY = -150f
        f.indicate()
        assertEquals(250, bar.atY)
        val field = { name: String -> Scrolling::class.java.getDeclaredField(name).apply { isAccessible = true } }
        val snap = Scrolling::class.java.getDeclaredMethod("snap", Float::class.java).apply { isAccessible = true }
        field("active").set(f.scrolling, listOf(s))
        field("sideways").setBoolean(f.scrolling, false)
        field("mode").setInt(f.scrolling, Scrolling.DRAGGING)
        s.nowY = 0f; s.pendY = 0f
        s.snapMandatory = true; s.snapPort[1] = 200f
        s.snaps[1] = floatArrayOf(-400f, -400f, -200f, -200f, 0f, 0f)
        s.stops[1] = BooleanArray(3)
        field("dragFrom").setFloat(f.scrolling, 0f)
        val target = snap.invoke(f.scrolling, -2000f) as Float?
        assertNotNull("column-reverse negative fling must snap", target)
        assertTrue("target is negative: $target", target!! < 0f)
    }

    @Test fun scrollIndicatorsAreSizedToEdgeStripsInsteadOfTheWholeViewport() {
        val v = Fixture(2)
        v.down(); v.under(v.reply(0)); v.told(2); v.indicate()
        val vBar = requireNotNull(v.scroller().bar)
        assertNull(v.scroller().barH)
        assertEquals(200, vBar.height)
        assertTrue("vertical indicator width (${vBar.width}) must be much narrower than port (200)", vBar.width < 200)
        assertEquals(200 - vBar.width.toFloat(), vBar.translationX, 0f)
        assertEquals(0f, vBar.translationY, 0f)
        assertEquals(200, vBar.extentY)

        // RTL places vertical indicator at the leading (left) edge.
        val rtlActivity = Robolectric.buildActivity(Activity::class.java).get().apply {
            applicationInfo.flags = applicationInfo.flags or android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL
        }
        val rtlView = ExactView(rtlActivity, false) {}
        val rtlParent = FrameLayout(rtlActivity).apply {
            layoutDirection = android.view.View.LAYOUT_DIRECTION_RTL
            addView(rtlView)
        }
        rtlView.layoutDirection = android.view.View.LAYOUT_DIRECTION_RTL
        rtlParent.measure(android.view.View.MeasureSpec.makeMeasureSpec(0, android.view.View.MeasureSpec.EXACTLY),
            android.view.View.MeasureSpec.makeMeasureSpec(0, android.view.View.MeasureSpec.EXACTLY))
        rtlParent.layout(0, 0, 0, 0)
        assertEquals(android.view.View.LAYOUT_DIRECTION_RTL, rtlView.layoutDirection)
        val rtlScrolling = Scrolling(rtlView)
        val down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 100f, 100f, 0)
        rtlScrolling.touch(down); down.recycle()
        rtlScrolling.under(rtlScrolling.serial, intArrayOf(0, 1, 0, 1, 2, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0, 200f.toBits(), 200f.toBits()))
        val rtlScroller = (v.scrollers.get(rtlScrolling) as Map<*, *>)[1] as Scrolling.Scroller
        v.indicate.invoke(rtlScrolling, rtlScroller)
        assertEquals(0f, requireNotNull(rtlScroller.bar).translationX, 0f)

        // Horizontal scroller uses a bottom strip.
        val h = Fixture(1)
        h.down(); h.under(h.reply(0)); h.told(1); h.indicate()
        val hBar = requireNotNull(h.scroller().bar)
        assertNull(h.scroller().barH)
        assertEquals(200, hBar.width)
        assertTrue("horizontal indicator height (${hBar.height}) must be much shorter than port (200)", hBar.height < 200)
        assertEquals(0f, hBar.translationX, 0f)
        assertEquals(200 - hBar.height.toFloat(), hBar.translationY, 0f)
        assertEquals(200, hBar.extentX)

        // Two-axis scroller mounts both edge strips and clears both on retirement.
        val both = Fixture(3)
        both.down(); both.under(both.reply(0)); both.told(3); both.indicate()
        val bV = requireNotNull(both.scroller().bar)
        val bH = requireNotNull(both.scroller().barH)
        assertTrue(bV.width < 200 && bV.height == 200)
        assertTrue(bH.width == 200 && bH.height < 200)
        both.scrolling.told(intArrayOf(1f.toBits()))
        assertNull(bV.parent)
        assertNull(bH.parent)
    }

    @Test fun unclaimedPortFlagRefitsPortWithoutRequiringClaim() {
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2); f.indicate()
        val bar = requireNotNull(f.scroller().bar)
        assertEquals(200, bar.height)
        f.scrolling.told(intArrayOf(
            1f.toBits(), 1, 2 or Scrolling.PORT_FLAG, 0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0,
            0, 40f.toBits(), 200f.toBits(), 120f.toBits(),
        ), 1L)
        assertEquals(40f, f.scroller().port.top, 0f)
        assertEquals(120, bar.height)
        assertEquals(f.view.top + 40f, bar.translationY, 0f)
    }

    @Test fun untouchedOuterRevisionDoesNotHaltInnerFling() {
        val f = Fixture(2)
        val down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 100f, 100f, 0)
        f.scrolling.touch(down); down.recycle()
        // Chain: inner (id=1) inside outer (id=2), both vertical
        f.scrolling.under(f.scrolling.serial, intArrayOf(
            0, 2, 0,
            1, 2, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0, 200f.toBits(), 200f.toBits(),
            2, 2, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0, 200f.toBits(), 200f.toBits(),
        ))
        val scrollers = Scrolling::class.java.getDeclaredField("scrollers").apply { isAccessible = true }.get(f.scrolling) as Map<*, *>
        val inner = scrollers[1] as Scrolling.Scroller
        val outer = scrollers[2] as Scrolling.Scroller
        f.scrolling.told(intArrayOf(
            1f.toBits(),
            1, 2, 0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0,
            2, 2, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0,
        ))
        Scrolling::class.java.getDeclaredField("active").apply { isAccessible = true }.set(f.scrolling, listOf(inner, outer))
        @Suppress("UNCHECKED_CAST")
        (Scrolling::class.java.getDeclaredField("held").apply { isAccessible = true }.get(f.scrolling) as MutableSet<Scrolling.Scroller>).add(inner)
        val modeField = Scrolling::class.java.getDeclaredField("mode").apply { isAccessible = true }
        modeField.setInt(f.scrolling, Scrolling.FLINGING)

        // Outer revision bumps while only inner is held by the active fling: fling survives
        f.scrolling.told(intArrayOf(
            1f.toBits(),
            1, 2, 0, 0, 0, 0, 0, 500f.toBits(), 500f.toBits(), 0, 0,
            2, 2, 1, 0, 10f.toBits(), 0, 10f.toBits(), 500f.toBits(), 500f.toBits(), 0, 0,
        ))
        assertEquals(Scrolling.FLINGING, modeField.getInt(f.scrolling))

        // Inner revision bumps: fling halts
        f.scrolling.told(intArrayOf(
            1f.toBits(),
            1, 2, 1, 0, 20f.toBits(), 0, 20f.toBits(), 500f.toBits(), 500f.toBits(), 0, 0,
            2, 2, 1, 0, 10f.toBits(), 0, 10f.toBits(), 500f.toBits(), 500f.toBits(), 0, 0,
        ))
        assertEquals(Scrolling.IDLE, modeField.getInt(f.scrolling))
    }

    @Test fun transformedScrollerIndicatorUsesAnimationMatrixAndClipsToViewportClip() {
        val f = Fixture(2)
        f.down(); f.under(f.reply(0)); f.told(2); f.indicate()
        val bar = requireNotNull(f.scroller().bar)
        assertNull(bar.animationMatrix)
        assertFalse(bar.hasClip)

        // skewX(45deg) about local (0, 0) placed at (20, 20), local size 100×200, clipped to [0, 0, 250, 250].
        f.scrolling.told(intArrayOf(
            1f.toBits(),
            1, 2 or Scrolling.PORT_FLAG or Scrolling.TRANSFORM_FLAG, 0,
            0, 0, 0, 0, 0, 500f.toBits(), 0, 0,
            // bounding box port (x, y, w, h)
            20f.toBits(), 20f.toBits(), 230f.toBits(), 200f.toBits(),
            // TRANSFORM_WORDS: localW, localH, sx, kx, ox, ky, sy, oy, clipX, clipY, clipW, clipH
            100f.toBits(), 200f.toBits(),
            1f.toBits(), 1f.toBits(), 20f.toBits(),
            0f.toBits(), 1f.toBits(), 20f.toBits(),
            0f.toBits(), 0f.toBits(), 250f.toBits(), 250f.toBits(),
        ), 1L)

        // Bar uses local height (200) and places its strip along the sheared right edge via setAnimationMatrix.
        assertEquals(200, bar.height)
        assertEquals(200, bar.extentY)
        assertEquals(0f, bar.translationX, 0f)
        assertEquals(0f, bar.translationY, 0f)
        val m = requireNotNull(bar.animationMatrix)
        val edge = floatArrayOf(bar.width.toFloat(), 0f, bar.width.toFloat(), 200f)
        m.mapPoints(edge)
        // Local top-right (100, 0) -> (120, 20); bottom-right (100, 200) -> (320, 220).
        assertEquals(120f, edge[0], 1e-3f)
        assertEquals(20f, edge[1], 1e-3f)
        assertEquals(320f, edge[2], 1e-3f)
        assertEquals(220f, edge[3], 1e-3f)
        assertTrue("viewport clip mapped into local clipPath", bar.hasClip)
        assertFalse(bar.clipPath.isEmpty)

        // Returning upright (statement without TRANSFORM_FLAG) clears animationMatrix and clipPath.
        f.scrolling.told(intArrayOf(
            1f.toBits(),
            1, 2 or Scrolling.PORT_FLAG, 0,
            0, 0, 0, 0, 0, 500f.toBits(), 0, 0,
            20f.toBits(), 20f.toBits(), 100f.toBits(), 200f.toBits(),
        ), 2L)
        assertNull(bar.animationMatrix)
        assertFalse(bar.hasClip)
        assertEquals(20f + 100f - bar.width, bar.translationX, 1e-3f)
        assertEquals(20f, bar.translationY, 1e-3f)
    }
}
