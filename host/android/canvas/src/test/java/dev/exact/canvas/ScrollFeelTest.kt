package dev.exact.canvas

import android.app.Activity
import android.os.SystemClock
import android.view.MotionEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
class ScrollFeelTest {
    @Test fun carrierRoutesFeelOpsAndPreservesSourceHoldPrecedence() {
        assertEquals(CarrierRoute.Feel, carrierRoute("""{"op":"feel","action":"info"}""", hasFinger = false).first)
        assertEquals(CarrierRoute.Feel, carrierRoute("""{"op":"feel","action":"start","target":4}""", hasFinger = false).first)
        assertEquals(CarrierRoute.Feel, carrierRoute("""{"op":"feel","action":"stop"}""", hasFinger = false).first)
        assertEquals(
            CarrierRoute.SourceHold,
            carrierRoute("""{"op":"prefer","op":"feel","faults":{"holdSource":"feed"}}""", hasFinger = false).first,
        )
    }

    @Test fun scrollFeelRecordsTouchesFramesAndMetricsAndDetachesCleanlyOnStop() {
        val activity = Robolectric.buildActivity(ExactActivity::class.java).get()
        val view = ExactView(activity, false) {}
        val feel = ScrollFeel(activity, view, targetId = 7, fallbackHeightDp = 640f)

        val started = feel.start()
        assertTrue(started.optBoolean("started"))
        assertTrue(view.scrollFeel === feel)
        assertNotNull(started.optJSONObject("hello"))

        val downTime = SystemClock.uptimeMillis()
        val down = MotionEvent.obtain(downTime, downTime, MotionEvent.ACTION_DOWN, 100f, 400f, 0)
        val move = MotionEvent.obtain(downTime, downTime + 16, MotionEvent.ACTION_MOVE, 100f, 340f, 0)
        val up = MotionEvent.obtain(downTime, downTime + 32, MotionEvent.ACTION_UP, 100f, 300f, 0)
        try {
            feel.touch(down)
            feel.touch(move)
            feel.touch(up)
        } finally {
            down.recycle()
            move.recycle()
            up.recycle()
        }

        val now = System.nanoTime()
        feel.sampleFrame(now)
        feel.sampleFrame(now + 16_666_667L)
        feel.recordMetric(
            intendedNs = now,
            vsyncNs = now + 500_000L,
            totalNs = 9_200_000L,
            uiNs = 3_100_000L,
            rtNs = 2_400_000L,
            deadlineNs = 16_600_000L,
            gpuNs = 1_500_000L,
            drop = 2,
        )

        val status = feel.status()
        assertTrue(status.optBoolean("active"))
        assertTrue(status.has("t"))
        assertEquals(3, status.optInt("touches"))
        assertEquals(2, status.optInt("frames"))
        assertEquals(1, status.optInt("metrics"))

        val stopped = feel.stop()
        assertTrue(stopped.optBoolean("stopped"))
        assertNull(view.scrollFeel)
        assertEquals(3, stopped.getJSONArray("touches").length())
        assertEquals("down", stopped.getJSONArray("touches").getJSONObject(0).getString("ph"))
        assertEquals("move", stopped.getJSONArray("touches").getJSONObject(1).getString("ph"))
        assertEquals("up", stopped.getJSONArray("touches").getJSONObject(2).getString("ph"))
        assertEquals(2, stopped.getJSONArray("frames").length())
        val m0 = stopped.getJSONArray("metrics").getJSONObject(0)
        assertEquals(9.2, m0.getDouble("totalMs"), 0.05)
        assertEquals(3.1, m0.getDouble("uiMs"), 0.05)
        assertEquals(2.4, m0.getDouble("rtMs"), 0.05)
        assertEquals(16.6, m0.getDouble("deadlineMs"), 0.05)
        assertEquals(1.5, m0.getDouble("gpuMs"), 0.05)
        assertEquals(2L, stopped.getLong("platformDroppedMetrics"))

        // Idempotent second stop reports stopped=false and stays detached.
        assertFalse(feel.stop().optBoolean("stopped"))
        assertNull(view.scrollFeel)
    }
}
