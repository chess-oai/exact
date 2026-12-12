package dev.exact.canvas

import android.view.InputDevice
import android.view.MotionEvent
import android.view.PointerIcon

/**
 * A mouse or touchpad over the page with no button down, or a pen above the screen (LLP 1055.000 D17): exact2 hovers
 * what is under it, a box or an SVG shape, as under a desktop's mouse ([Native.hover]), and the view shows the CSS
 * `cursor` there as Android's own [PointerIcon] ([show]). The hover goes on to the views the page hosts under it (a
 * frame's WebView, a field), which hover too. A finger hovers nothing: the only finger that hovers is one TalkBack
 * explores with, and [Root] gives that one to [Access].
 */
internal class Hover(private val view: ExactView) {
    /** Whether [e] is a mouse's or a pen's hover, which exact2 is told of ([android.view.View.onHoverEvent]). Its point
     * is told in the window's pixels, since the view may not yet stand where exact2 last placed the page
     * ([ExactActivity]'s `chrome`): exact2 finds the page's point under it as the page is placed when it looks. A
     * hover that comes while [Contacts] holds a touch's events behind its down's hit reply waits behind them, so
     * exact2 hears a click's release before the move that came after it. */
    fun heard(e: MotionEvent): Boolean {
        if (pointer(e) == NONE || !e.isHover) return false
        val x = e.x + view.x
        val y = e.y + view.y
        if (!view.contacts.holds(e, x, y)) told(e, x, y)
        return true
    }

    /** Hover [e], one [heard] took, to exact2 at ([x], [y]), the window's pixels. */
    fun told(e: MotionEvent, x: Float, y: Float) {
        val pen = pointer(e) == PEN
        val at = e.sampleNanos(e.historySize)
        when (e.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> tell(x, y, pen, left = false, at)
            // A mouse button going down ends the hover first; its press is a touch, under which the pointer stays. A
            // pen ends it as it reaches the screen, where it is a contact, which hovers nothing.
            MotionEvent.ACTION_HOVER_EXIT -> if (pen || e.buttonState == 0) tell(x, y, pen, left = true, at)
        }
    }

    private fun tell(x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
        if (!view.started) return
        val o = view.owner
        if (o != null) o.hover(x, y, pen, left, at) else { Native.hover(x, y, pen, left, at); view.pump() }
    }

    /** Called when [show] updates the pointer icon so separate panes ([Surfaces], [Bars]) match it. */
    var panes: ((PointerIcon?) -> Unit)? = null

    /** The pointer icon exact2 names after a turn ([Native.pointerIcon]), on the main thread: none for -1, so the
     * platform's own shows, [PointerIcon.TYPE_NULL] for [HIDE], or the view's own icon kept for [UNCHANGED]. */
    fun show(type: Int) {
        if (type == UNCHANGED) return
        val icon = when {
            type == -1 -> null
            type == HIDE -> PointerIcon.getSystemIcon(view.context, PointerIcon.TYPE_NULL)
            type > 0 -> PointerIcon.getSystemIcon(view.context, type)
            else -> throw IllegalStateException("pointer icon type $type")
        }
        view.pointerIcon = icon
        panes?.invoke(icon)
    }

    companion object {
        const val NONE = 0
        const val MOUSE = 1
        const val PEN = 2
        /** [Native.pointerIcon]'s answer while the view shows the icon it was last given (`ICON_UNCHANGED`). */
        const val UNCHANGED = 0
        /** [Native.pointerIcon]'s answer for `cursor: none` (`PointerIcon.TYPE_NULL`, `ICON_HIDE`). */
        const val HIDE = -2

        /** What hovers in [e]: the mouse, or a touchpad's pointer ([touchpad]); a pen, a drawing tablet's too; or [NONE]
         * for a finger on the screen, which hovers only while TalkBack explores. */
        fun pointer(e: MotionEvent): Int = when (e.getToolType(0)) {
            MotionEvent.TOOL_TYPE_MOUSE -> MOUSE
            MotionEvent.TOOL_TYPE_STYLUS, MotionEvent.TOOL_TYPE_ERASER -> PEN
            else -> if (e.touchpad(0)) MOUSE else NONE
        }

        /** Deliver a mouse's, touchpad's or pen's hover [e] in a [Pane]'s own pixels to [tell]. Returns true when [e]
         * is a mouse or pen hover so the pane's parent tracks it as hovered and sends exit when the pointer leaves. */
        fun pane(e: MotionEvent, tell: (Float, Float, Boolean, Boolean, Long) -> Unit): Boolean {
            val kind = pointer(e)
            if (kind == NONE || !e.isHover) return false
            val pen = kind == PEN
            val at = e.sampleNanos(e.historySize)
            when (e.actionMasked) {
                MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> tell(e.x, e.y, pen, false, at)
                MotionEvent.ACTION_HOVER_EXIT -> if (pen || e.buttonState == 0) tell(e.x, e.y, pen, true, at)
            }
            return true
        }

        fun surface(serial: Int, x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
            val o = Exact.owner
            if (o != null) o.surfaceHover(serial, x, y, pen, left, at)
            else { Native.surfaceHover(serial, x, y, pen, left, at); Exact.mainThreadTurned() }
        }

        fun bar(which: Int, x: Float, y: Float, pen: Boolean, left: Boolean, at: Long) {
            val o = Exact.owner
            if (o != null) o.barHover(which, x, y, pen, left, at)
            else { Native.barHover(which, x, y, pen, left, at); Exact.mainThreadTurned() }
        }
    }
}

/** Whether this event is a hover's: the pointer came over the view, moved over it, or left it. */
internal val MotionEvent.isHover: Boolean
    get() = actionMasked == MotionEvent.ACTION_HOVER_ENTER || actionMasked == MotionEvent.ACTION_HOVER_MOVE ||
        actionMasked == MotionEvent.ACTION_HOVER_EXIT

/** Whether pointer [i] of this event is a touchpad's: Android names it a finger, from a mouse's source. A drawing
 * tablet's pen comes from a mouse's source too, and names itself a pen. */
internal fun MotionEvent.touchpad(i: Int): Boolean =
    getToolType(i) == MotionEvent.TOOL_TYPE_FINGER && isFromSource(InputDevice.SOURCE_MOUSE)

/**
 * What touches at pointer [i] of a touch's down, as exact2 is told of it for the whole touch ([Native.touch]): its tool
 * type, except that a touchpad's click is the mouse. A touchpad's pointer that comes down with a button pressed clicks
 * (on Android 14 a tap-to-click does too), and it is the mouse that hovered there, so its release leaves the hover
 * where it is. Read it at the down: the release carries no button. A touchpad's swipe or pinch comes down with no
 * button and stays fingers, each a pointer of its own, as does a tap that names no button.
 */
internal fun MotionEvent.tool(i: Int): Int =
    if (touchpad(i) && buttonState != 0) MotionEvent.TOOL_TYPE_MOUSE else getToolType(i)
