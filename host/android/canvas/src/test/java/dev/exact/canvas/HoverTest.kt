package dev.exact.canvas

import android.app.Activity
import android.content.Context
import android.graphics.Matrix
import android.graphics.RenderNode
import android.view.InputDevice
import android.view.MotionEvent
import android.view.PointerIcon
import android.view.View
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.widget.FrameLayout
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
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
import org.robolectric.shadow.api.Shadow
import java.io.File

/**
 * A mouse or a touchpad over the page with no button down, or a pen above it ([Hover], LLP 1055.000 D17), its hover
 * events dispatched through [Root] as the window dispatches them: what exact2's thread is told, what the view under the
 * page still hears, the pointer icon the view shows, and the hovers exact2 is not told (a button going down, a finger,
 * and what TalkBack explores).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [HoverTest.Thread::class, HoverTest.Host::class])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@LooperMode(LooperMode.Mode.PAUSED)
class HoverTest {
    @Implements(Owner::class, isInAndroidSdk = false)
    class Thread {
        /** Each hover exact2 heard: "pen " for a pen's, then its point in whole pixels, or "left". */
        val told = ArrayList<String>()
        @Implementation fun __constructor__(hwbuf: Boolean, fast: Boolean, priority: Int, intent: (String) -> String?) {}
        @Implementation fun hover(x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
            told.add((if (pen) "pen " else "") + if (left) "left" else "${x.toInt()},${y.toInt()}")
        }
        @Implementation fun surfaceHover(serial: Int, x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
            told.add("s$serial " + (if (pen) "pen " else "") + if (left) "left" else "${x.toInt()},${y.toInt()}")
        }
        @Implementation fun barHover(which: Int, x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
            told.add("b$which " + (if (pen) "pen " else "") + if (left) "left" else "${x.toInt()},${y.toInt()}")
        }
        @Implementation fun touching(on: Boolean, tool: Int) {}
        @Implementation fun running(on: Boolean) {}
        @Implementation fun timerReader(view: Any) {}
        @Implementation fun timerReport(view: Any, scrolling: Boolean, sampling: Boolean, applied: Long, began: Long, ended: Long) {}
    }

    @Implements(Native::class, isInAndroidSdk = false)
    class Host {
        companion object {
            @JvmStatic @Implementation fun __staticInitializer__() {}
        }
    }

    private lateinit var activity: Activity
    private lateinit var root: Root
    private lateinit var view: ExactView
    private lateinit var thread: Thread
    /** A view the page hosts under its lower half, as a frame's WebView is ([Natives]), and the hovers it heard, each
     * its action and its point in the view's own whole pixels. */
    private lateinit var under: View
    private val heard = ArrayList<String>()

    @Before fun setUp() {
        activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        activity.intent.putExtra("warm", "0")
        view = ExactView(activity, false) {}
        under = View(activity).apply {
            isClickable = true
            setOnHoverListener { _, e -> heard.add("${MotionEvent.actionToString(e.actionMasked)} ${e.x.toInt()},${e.y.toInt()}"); false }
        }
        root = Root(activity).also {
            it.addView(under, FrameLayout.LayoutParams(400, 400).apply { topMargin = 400 })
            it.addView(view, FrameLayout.LayoutParams(400, 800))
        }
        activity.setContentView(root)
        val owner = Owner(false, false, 0) { null }
        thread = Shadow.extract(owner)
        view.owner = owner
        view.ownerStarted(true)
        // Laid out once exact2 runs on its thread, so the view boots nothing of its own.
        layOut()
    }

    private fun layOut() {
        val exactly = { px: Int -> View.MeasureSpec.makeMeasureSpec(px, View.MeasureSpec.EXACTLY) }
        root.measure(exactly(400), exactly(800))
        root.layout(0, 0, 400, 800)
    }

    /** A hover [action] at ([x], [y]) from [source] with [buttons] down, dispatched to the window's content. */
    private fun hover(
        action: Int, x: Float, y: Float, source: Int = InputDevice.SOURCE_MOUSE, buttons: Int = 0, tool: Int = toolOf(source),
    ) = event(action, x, y, source, buttons, tool) { root.dispatchGenericMotionEvent(it) }

    /** The tool a mouse, a pen or a touchscreen names its pointer. */
    private fun toolOf(source: Int) = when (source) {
        InputDevice.SOURCE_MOUSE -> MotionEvent.TOOL_TYPE_MOUSE
        InputDevice.SOURCE_STYLUS -> MotionEvent.TOOL_TYPE_STYLUS
        else -> MotionEvent.TOOL_TYPE_FINGER
    }

    private fun <T> event(action: Int, x: Float, y: Float, source: Int, buttons: Int = 0, tool: Int = toolOf(source), f: (MotionEvent) -> T): T {
        val props = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = tool })
        val coords = arrayOf(MotionEvent.PointerCoords().apply { this.x = x; this.y = y })
        val e = MotionEvent.obtain(0, 0, action, 1, props, coords, 0, buttons, 1f, 1f, 0, 0, source, 0)
        try { return f(e) } finally { e.recycle() }
    }

    private fun icon(type: Int) = PointerIcon.getSystemIcon(activity, type)

    /** The icon the window shows at ([x], [y]), as Android resolves it from the topmost view that names one. */
    private fun shown(x: Float, y: Float): PointerIcon? =
        event(MotionEvent.ACTION_HOVER_MOVE, x, y, InputDevice.SOURCE_MOUSE) { root.onResolvePointerIcon(it, 0) }

    @Test fun aMouseHoversThePageAndTheViewUnderIt() {
        hover(MotionEvent.ACTION_HOVER_ENTER, 40f, 60f)
        hover(MotionEvent.ACTION_HOVER_MOVE, 40f, 460f)
        hover(MotionEvent.ACTION_HOVER_MOVE, 50f, 470f)
        hover(MotionEvent.ACTION_HOVER_MOVE, 50f, 70f)
        hover(MotionEvent.ACTION_HOVER_EXIT, 50f, 70f)
        assertEquals(listOf("40,60", "40,460", "50,470", "50,70", "left"), thread.told)
        // The hosted view hears the mouse over it, as it did with no page over it. As `ViewGroup.dispatchHoverEvent`
        // does, the move that takes the mouse off it reaches it before the exit it makes of that move.
        val enter = "ACTION_HOVER_ENTER"; val move = "ACTION_HOVER_MOVE"; val exit = "ACTION_HOVER_EXIT"
        assertEquals(listOf("$enter 40,60", "$move 40,60", "$move 50,70", "$move 50,-330", "$exit 50,-330"), heard)
    }

    /** The view stands where exact2 placed the page, below a bar here, and exact2 is told the window's point: it may
     * have placed the page elsewhere since, and finds the page's point there as it has placed it. */
    @Test fun aHoverIsToldAtTheWindowsPoint() {
        view.layoutParams = FrameLayout.LayoutParams(400, 760).apply { topMargin = 40 }
        layOut()
        hover(MotionEvent.ACTION_HOVER_ENTER, 40f, 100f)
        assertEquals(listOf("40,100"), thread.told)
    }

    @Test fun theViewShowsTheIconExact2NamesAndOtherwiseTheOneUnderIt() {
        under.pointerIcon = icon(PointerIcon.TYPE_TEXT)
        view.hover.show(PointerIcon.TYPE_HAND)
        assertEquals(icon(PointerIcon.TYPE_HAND), view.pointerIcon)
        assertEquals(icon(PointerIcon.TYPE_HAND), shown(40f, 460f))
        view.hover.show(Hover.UNCHANGED)
        assertEquals(icon(PointerIcon.TYPE_HAND), view.pointerIcon)
        // `cursor: none` maps to `PointerIcon.TYPE_NULL` via `Hover.HIDE`.
        view.hover.show(Hover.HIDE)
        assertEquals(icon(PointerIcon.TYPE_NULL), view.pointerIcon)
        // `auto`, a hosted view, or a pointer gone: Android's own shows, or the view's under the page.
        view.hover.show(-1)
        assertNull(view.pointerIcon)
        assertEquals(icon(PointerIcon.TYPE_TEXT), shown(40f, 460f))
        assertNull(shown(40f, 60f))
    }

    @Test fun aButtonGoingDownLeavesTheHoverToItsPress() {
        hover(MotionEvent.ACTION_HOVER_ENTER, 40f, 60f)
        // Android ends the hover as the button goes down; the press that follows is a touch, under which the pointer
        // stays where it is.
        hover(MotionEvent.ACTION_HOVER_EXIT, 40f, 60f, buttons = MotionEvent.BUTTON_PRIMARY)
        assertEquals(listOf("40,60"), thread.told)
        // After its release the hover goes on, and an exit with no button down is the mouse leaving.
        hover(MotionEvent.ACTION_HOVER_ENTER, 40f, 60f)
        hover(MotionEvent.ACTION_HOVER_EXIT, 40f, 60f)
        assertEquals(listOf("40,60", "40,60", "left"), thread.told)
    }

    @Test fun aTouchpadsPointerHoversAsTheMouseAndADrawingTabletsPenAsAPen() {
        // A touchpad names its pointer a finger, from a mouse's source ([touchpad]).
        val pad = MotionEvent.TOOL_TYPE_FINGER
        hover(MotionEvent.ACTION_HOVER_ENTER, 40f, 60f, tool = pad)
        hover(MotionEvent.ACTION_HOVER_EXIT, 40f, 60f, tool = pad)
        // A drawing tablet's pen comes from a mouse's source too, and names itself a pen.
        val tablet = InputDevice.SOURCE_MOUSE or InputDevice.SOURCE_STYLUS
        hover(MotionEvent.ACTION_HOVER_ENTER, 50f, 70f, tablet, tool = MotionEvent.TOOL_TYPE_STYLUS)
        hover(MotionEvent.ACTION_HOVER_EXIT, 50f, 70f, tablet, tool = MotionEvent.TOOL_TYPE_STYLUS)
        assertEquals(listOf("40,60", "left", "pen 50,70", "pen left"), thread.told)
    }

    @Test fun aPenHoversAsAPenAndAFingerNothing() {
        hover(MotionEvent.ACTION_HOVER_ENTER, 40f, 60f, InputDevice.SOURCE_STYLUS)
        hover(MotionEvent.ACTION_HOVER_MOVE, 50f, 70f, InputDevice.SOURCE_STYLUS)
        // A pen leaves its hover as it reaches the screen, its barrel button held or not.
        hover(MotionEvent.ACTION_HOVER_EXIT, 50f, 70f, InputDevice.SOURCE_STYLUS, MotionEvent.BUTTON_STYLUS_PRIMARY)
        for (action in listOf(MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE, MotionEvent.ACTION_HOVER_EXIT))
            hover(action, 60f, 80f, InputDevice.SOURCE_TOUCHSCREEN)
        assertEquals(listOf("pen 40,60", "pen 50,70", "pen left"), thread.told)
    }

    @Test fun whileTalkBackExploresAFingerOverANodeIsItsAloneAndAMouseIsThePagesToo() {
        val manager = shadowOf(activity.getSystemService(AccessibilityManager::class.java))
        manager.setEnabled(true)
        manager.setTouchExplorationEnabled(true)
        root.accessible = true
        root.access.told(Access.Told(AccessTest.statement(listOf(AccessTest.Said(1, 0, Access.GROUP, "Ochre dunes")))))
        val entered = {
            manager.sentAccessibilityEvents.filter { it.eventType == AccessibilityEvent.TYPE_VIEW_HOVER_ENTER }
        }
        // A finger exploring the node is TalkBack's.
        hover(MotionEvent.ACTION_HOVER_ENTER, 10f, 10f, InputDevice.SOURCE_TOUCHSCREEN)
        hover(MotionEvent.ACTION_HOVER_EXIT, 10f, 10f, InputDevice.SOURCE_TOUCHSCREEN)
        assertEquals(emptyList<String>(), thread.told)
        assertEquals(listOf("[Ochre dunes]"), entered().map { it.text.toString() })
        // A mouse over it hovers the page too, and TalkBack is told of the node last.
        hover(MotionEvent.ACTION_HOVER_ENTER, 10f, 10f)
        assertEquals("[Ochre dunes]", entered().last().text.toString())
        assertEquals(2, entered().count { it.text.toString() == "[Ochre dunes]" })
        hover(MotionEvent.ACTION_HOVER_MOVE, 200f, 300f)
        hover(MotionEvent.ACTION_HOVER_EXIT, 200f, 300f)
        assertEquals(listOf("10,10", "200,300", "left"), thread.told)
    }

    @Test fun aPaneForwardsMouseTouchpadAndPenHoverAndRespectsTalkBack() {
        val manager = shadowOf(activity.getSystemService(AccessibilityManager::class.java))
        manager.setEnabled(true)
        manager.setTouchExplorationEnabled(true)
        val paneTold = ArrayList<String>()
        val pane = Pane(
            activity, HashMap(), { _, _, _, _ -> }, null,
            hover = { x, y, pen, left, _ ->
                paneTold.add((if (pen) "pen " else "") + if (left) "left" else "${x.toInt()},${y.toInt()}")
            },
        )
        pane.access = Access(pane).also {
            it.told(Access.Told(AccessTest.statement(listOf(AccessTest.Said(1, 0, Access.BUTTON, "Rename")))))
        }
        // Center pane inside a backdrop FrameLayout, mirroring an alert Dialog window.
        val backdrop = FrameLayout(activity).apply {
            addView(pane, FrameLayout.LayoutParams(200, 120).apply { leftMargin = 50; topMargin = 80 })
        }
        activity.setContentView(backdrop)
        val exactly = { px: Int -> View.MeasureSpec.makeMeasureSpec(px, View.MeasureSpec.EXACTLY) }
        backdrop.measure(exactly(400), exactly(400))
        backdrop.layout(0, 0, 400, 400)

        fun send(action: Int, x: Float, y: Float, source: Int = InputDevice.SOURCE_MOUSE, buttons: Int = 0, tool: Int = toolOf(source)) =
            event(action, x, y, source, buttons, tool) { backdrop.dispatchGenericMotionEvent(it) }

        val entered = {
            manager.sentAccessibilityEvents.filter { it.eventType == AccessibilityEvent.TYPE_VIEW_HOVER_ENTER }
        }
        // Finger exploration is TalkBack's alone.
        send(MotionEvent.ACTION_HOVER_ENTER, 60f, 90f, InputDevice.SOURCE_TOUCHSCREEN)
        send(MotionEvent.ACTION_HOVER_EXIT, 60f, 90f, InputDevice.SOURCE_TOUCHSCREEN)
        assertEquals(emptyList<String>(), paneTold)
        assertEquals(listOf("[Rename]"), entered().map { it.text.toString() })

        // Mouse enters pane (local 10,10), moves inside, presses down (exit with button ignored), then re-enters and leaves onto backdrop.
        send(MotionEvent.ACTION_HOVER_ENTER, 60f, 90f)
        assertEquals("[Rename]", entered().last().text.toString())
        send(MotionEvent.ACTION_HOVER_MOVE, 110f, 130f)
        send(MotionEvent.ACTION_HOVER_EXIT, 110f, 130f, buttons = MotionEvent.BUTTON_PRIMARY)
        assertEquals(listOf("10,10", "60,50"), paneTold)
        send(MotionEvent.ACTION_HOVER_ENTER, 110f, 130f)
        // As `ViewGroup.dispatchHoverEvent` does, moving onto backdrop sends the outside move before the exit.
        send(MotionEvent.ACTION_HOVER_MOVE, 10f, 10f)
        assertEquals(listOf("10,10", "60,50", "60,50", "-40,-70", "left"), paneTold)

        // Touchpad hovers as mouse; pen hovers as pen and always exits on touchdown even with button held.
        paneTold.clear()
        send(MotionEvent.ACTION_HOVER_ENTER, 70f, 100f, tool = MotionEvent.TOOL_TYPE_FINGER)
        send(MotionEvent.ACTION_HOVER_EXIT, 70f, 100f, tool = MotionEvent.TOOL_TYPE_FINGER)
        send(MotionEvent.ACTION_HOVER_ENTER, 80f, 110f, InputDevice.SOURCE_STYLUS)
        send(MotionEvent.ACTION_HOVER_EXIT, 80f, 110f, InputDevice.SOURCE_STYLUS, MotionEvent.BUTTON_STYLUS_PRIMARY)
        assertEquals(listOf("20,20", "left", "pen 30,30", "pen left"), paneTold)

        // PointerIcon forwarded via Hover.panes updates the Pane's resolved icon.
        view.hover.panes = { pane.pointerIcon = it }
        view.hover.show(PointerIcon.TYPE_HAND)
        assertEquals(
            icon(PointerIcon.TYPE_HAND),
            event(MotionEvent.ACTION_HOVER_MOVE, 70f, 100f, InputDevice.SOURCE_MOUSE) { backdrop.onResolvePointerIcon(it, 0) },
        )
        view.hover.show(-1)
        assertNull(event(MotionEvent.ACTION_HOVER_MOVE, 70f, 100f, InputDevice.SOURCE_MOUSE) { backdrop.onResolvePointerIcon(it, 0) })
    }

    @Test fun moduleAndHatchViewsHearHoverAndShowPointerIconAtTheirDrawnBounds() {
        val moduleHover = ArrayList<String>()
        val hatchHover = ArrayList<String>()
        lateinit var moduleView: View
        lateinit var hatchView: View
        val module = object : NativeModule {
            override fun create(context: Context, props: JSONObject) = View(context).apply {
                isClickable = true
                pointerIcon = icon(PointerIcon.TYPE_GRAB)
                setOnHoverListener { _, e ->
                    moduleHover.add("${MotionEvent.actionToString(e.actionMasked)} ${e.x.toInt()},${e.y.toInt()}")
                    false
                }
                moduleView = this
            }
            override fun update(view: View, props: JSONObject) {}
        }
        val natives = Natives(activity, { File(".") }, mapOf("probe" to module))
        natives.hatched = { _, ctx ->
            View(ctx).apply {
                isClickable = true
                pointerIcon = icon(PointerIcon.TYPE_CROSSHAIR)
                setOnHoverListener { _, e ->
                    hatchHover.add("${MotionEvent.actionToString(e.actionMasked)} ${e.x.toInt()},${e.y.toInt()}")
                    false
                }
                hatchView = this
            }
        }
        val origins = PaintedOrigins().apply { hasHostedViews = true }
        natives.origins = origins
        natives.ensure(2, 2, 100, 60, """{"module":"probe","props":"{}"}""", 0)
        natives.ensure(5, 5, 80, 50, "{}", 0)

        root.removeAllViews()
        root.addView(natives, FrameLayout.LayoutParams(400, 800))
        root.addView(view, FrameLayout.LayoutParams(400, 800))
        layOut()

        // Draw module at (120, 240) and hatch at (20, 420), away from their (0, 0) layout origin.
        origins.record(
            null,
            listOf(
                PaintedOrigins.Placement(natives.node(2)!!, 120f, 240f),
                PaintedOrigins.Placement(natives.node(5)!!, 20f, 420f),
            ),
        )
        // Exact2 returns -1 (null icon) over hosted views so Android resolves the hosted view's own icon.
        view.hover.show(-1)

        // At laid-out (0, 0) neither hosted view hears hover or resolves its PointerIcon.
        hover(MotionEvent.ACTION_HOVER_ENTER, 10f, 10f)
        assertTrue("module must not hear hover at layout origin", moduleHover.isEmpty())
        assertTrue("hatch must not hear hover at layout origin", hatchHover.isEmpty())
        assertNull(shown(10f, 10f))

        // Over the module's drawn bounds (120..220, 240..300): hears local (20, 20) and shows GRAB.
        hover(MotionEvent.ACTION_HOVER_MOVE, 140f, 260f)
        assertEquals(listOf("ACTION_HOVER_ENTER 20,20", "ACTION_HOVER_MOVE 20,20"), moduleHover)
        assertEquals(icon(PointerIcon.TYPE_GRAB), shown(140f, 260f))

        // Over the hatch's drawn bounds (20..100, 420..470): module exits, hatch enters at local (25, 15) and shows CROSSHAIR.
        hover(MotionEvent.ACTION_HOVER_MOVE, 45f, 435f)
        assertTrue(moduleHover.last().startsWith("ACTION_HOVER_EXIT"))
        assertEquals(listOf("ACTION_HOVER_ENTER 25,15", "ACTION_HOVER_MOVE 25,15"), hatchHover)
        assertEquals(icon(PointerIcon.TYPE_CROSSHAIR), shown(45f, 435f))

        // Under CSS scale(0.5) at (120, 240) (matrix postConcat scales origin to (60, 120), size 50x30): (80, 130) -> local (40, 20).
        moduleHover.clear()
        val half = Matrix().apply { setScale(0.5f, 0.5f) }
        origins.record(null, listOf(PaintedOrigins.Placement(natives.node(2)!!, 120f, 240f, matrix = half)))
        hover(MotionEvent.ACTION_HOVER_MOVE, 80f, 130f)
        assertEquals(listOf("ACTION_HOVER_ENTER 40,20", "ACTION_HOVER_MOVE 40,20"), moduleHover)
        assertEquals(icon(PointerIcon.TYPE_GRAB), shown(80f, 130f))
        // Past scaled width (120 > 110) is outside the module.
        assertNull(shown(120f, 130f))

        // Hidden module moves off-window and stops matching hover/PointerIcon.
        natives.ensure(2, 2, 100, 60, """{"module":"probe","props":"{}"}""", 0, hidden = true)
        hover(MotionEvent.ACTION_HOVER_MOVE, 80f, 130f)
        assertNull(shown(80f, 130f))
        assertTrue(moduleView.translationX < -10000f)
        assertTrue(hatchView.translationX < -10000f)
    }
}
