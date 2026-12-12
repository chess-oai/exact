package dev.exact.canvas

import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.view.View
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * A custom NativeModule view that calls `invalidate()` on consecutive frames (e.g. a Choreographer-
 * or ValueAnimator-driven animation) must notify `Natives` on every frame after `refresh()` records
 * it. Calling `View.draw(c)` directly leaves Android's `PFLAG_INVALIDATED` flag set, causing
 * `View.invalidate()` on frame 2+ to short-circuit without calling `onDescendantInvalidated`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NativesInvalidationTest {
    private class AnimatedView(context: Context) : View(context) {
        var draws = 0
        override fun onDraw(canvas: Canvas) {
            draws++
        }
    }

    private object AnimatedModule : NativeModule {
        override fun create(context: Context, props: JSONObject): View = AnimatedView(context)
        override fun update(view: View, props: JSONObject) {}
    }

    private fun element() =
        JSONObject().put("module", "test-animated").put("props", "{}").toString()

    @Test fun consecutiveInvalidateCallsReRecordCustomModuleView() {
        val controller = Robolectric.buildActivity(Activity::class.java).create()
        val activity = controller.get()
        activity.window.setFlags(
            android.view.WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
            android.view.WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
        )
        val natives = Natives(activity, { File(".") }, mapOf("test-animated" to AnimatedModule))
        activity.setContentView(natives)
        controller.start().resume().visible()

        natives.ensure(1, 2, 100, 100, element(), 0)
        val view = natives.getChildAt(0) as AnimatedView
        // Verify hardware-accelerated attach path (API 26+ real devices always run hardware-accelerated).
        val attachField = View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }
        val attachInfo = attachField.get(view)!!
        val hwField = attachInfo.javaClass.getDeclaredField("mHardwareAccelerated").apply { isAccessible = true }
        hwField.setBoolean(attachInfo, true)
        assertTrue("view must be hardware-accelerated to exercise PFLAG_INVALIDATED", view.isHardwareAccelerated)

        val pfField = View::class.java.getDeclaredField("mPrivateFlags").apply { isAccessible = true }
        val pflagDrawn = View::class.java.getDeclaredField("PFLAG_DRAWN").apply { isAccessible = true }.getInt(null)
        val pflagInvalidated = View::class.java.getDeclaredField("PFLAG_INVALIDATED").apply { isAccessible = true }.getInt(null)

        val initialDraws = view.draws
        assertTrue("initial ensure records frame 0", initialDraws >= 1)
        // After recording, Android's display-list invalidation state must be clean:
        // PFLAG_INVALIDATED must be clear and PFLAG_DRAWN set, otherwise View.invalidate() on real
        // hardware-accelerated devices skips notifying Natives.onDescendantInvalidated.
        val pf0 = pfField.getInt(view)
        assertEquals("PFLAG_INVALIDATED must be cleared after record()", 0, pf0 and pflagInvalidated)
        assertNotEquals("PFLAG_DRAWN must be set after record()", 0, pf0 and pflagDrawn)

        // Frame 1 invalidation
        view.invalidate()
        assertTrue("frame 1 invalidation marks element dirty", natives.refresh())
        assertEquals(initialDraws + 1, view.draws)
        val pf1 = pfField.getInt(view)
        assertEquals("PFLAG_INVALIDATED must be cleared after refresh()", 0, pf1 and pflagInvalidated)

        // Frame 2 invalidation
        view.invalidate()
        assertTrue("frame 2 invalidation must still mark element dirty", natives.refresh())
        assertEquals(initialDraws + 2, view.draws)

        // Frame 3 after hover places the module at its drawn offset: drawChild must still clear PFLAG_INVALIDATED.
        val origins = PaintedOrigins().apply { hasHostedViews = true }
        natives.origins = origins
        origins.record(null, listOf(PaintedOrigins.Placement(natives.node(1)!!, 120f, 240f)))
        val props = arrayOf(android.view.MotionEvent.PointerProperties().apply { id = 0; toolType = android.view.MotionEvent.TOOL_TYPE_MOUSE })
        val coords = arrayOf(android.view.MotionEvent.PointerCoords().apply { x = 140f; y = 260f })
        val hover = android.view.MotionEvent.obtain(0, 0, android.view.MotionEvent.ACTION_HOVER_ENTER, 1, props, coords, 0, 0, 1f, 1f, 0, 0, android.view.InputDevice.SOURCE_MOUSE, 0)
        try { natives.dispatchGenericMotionEvent(hover) } finally { hover.recycle() }
        assertEquals(120f, view.translationX, 0f)
        assertEquals(240f, view.translationY, 0f)
        view.invalidate()
        assertTrue("translated module view must still re-record on invalidate()", natives.refresh())
        assertEquals(initialDraws + 3, view.draws)
        val pf3 = pfField.getInt(view)
        assertEquals("PFLAG_INVALIDATED must stay cleared when translated", 0, pf3 and pflagInvalidated)
    }
}
