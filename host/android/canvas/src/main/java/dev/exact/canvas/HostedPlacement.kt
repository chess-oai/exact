package dev.exact.canvas

import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.RenderNode
import android.view.View
import kotlin.math.atan2
import kotlin.math.hypot
import kotlin.math.roundToInt

/**
 * Places hosted views in [Natives] at their drawn positions: media controllers before drawing
 * (`placeControls`, LLP 1042.001 D4) and module/hatch views before hover dispatch and `PointerIcon`
 * resolution (LLP 1055.000 D17), so Android dispatches mouse/pen hover and resolves `PointerIcon`
 * where the page draws them rather than where they were laid out at `(0, 0)`.
 */
internal class HostedPlacement {
    /** True while moving a controller or hosted view to where it is drawn (not a change of its drawing). */
    var placing = false
        private set
    private val matrix = Matrix()
    private val inverse = Matrix()
    private val values = FloatArray(9)
    private val point = FloatArray(2)
    private val location = IntArray(2)
    private val visible = RectF()

    inline fun moving(block: () -> Unit) {
        placing = true
        try { block() } finally { placing = false }
    }

    /** Project a video's picture-in-picture source rect into window pixels. */
    fun pictureHint(host: View, node: RenderNode, w: Int, h: Int, pictureBounds: RectF?, origins: PaintedOrigins?): Rect {
        val hint = Rect(0, 0, w, h)
        if (origins?.transform(node, matrix) == true) {
            visible.set(pictureBounds ?: RectF(hint))
            if (!visible.intersect(0f, 0f, w.toFloat(), h.toFloat())) visible.setEmpty()
            matrix.mapRect(visible)
            visible.roundOut(hint)
            host.getLocationInWindow(location)
            hint.offset(location[0], location[1])
        } else hint.setEmpty()
        return hint
    }

    /** Position a media controller at its drawn origin, or off-window when hidden or unpainted. */
    fun positionControl(view: View, node: RenderNode, w: Int, hidden: Boolean, origins: PaintedOrigins?): Boolean {
        val drawn = !hidden && origins?.transform(node, matrix) == true
        point.fill(0f)
        if (drawn) matrix.mapPoints(point) else point[0] = -(w + 100000f)
        val x = point[0].roundToInt().toFloat()
        val y = point[1].roundToInt().toFloat()
        if (view.translationX != x) view.translationX = x
        if (view.translationY != y) view.translationY = y
        return drawn
    }

    /** Position a module or hatch view at its drawn affine transform, or off-window when hidden or wholly clipped. */
    fun positionHosted(view: View, node: RenderNode, w: Int, h: Int, hidden: Boolean, origins: PaintedOrigins?) {
        visible.set(0f, 0f, w.toFloat(), h.toFloat())
        val drawn = !hidden && w > 0 && h > 0 && origins?.transform(node, matrix, visible) == true && !visible.isEmpty
        if (!drawn) {
            park(view, w)
            return
        }
        matrix.getValues(values)
        val a = values[Matrix.MSCALE_X]
        val b = values[Matrix.MSKEW_Y]
        val c = values[Matrix.MSKEW_X]
        val d = values[Matrix.MSCALE_Y]
        val sx = hypot(a, b)
        val angle = if (sx == 0f) atan2(-c, d) else atan2(b, a)
        val deg = Math.toDegrees(angle.toDouble()).toFloat()
        val sy = if (sx == 0f) hypot(c, d) else (a * d - b * c) / sx
        val untransformed = sx == 1f && sy == 1f && deg == 0f
        val tx = if (untransformed) values[Matrix.MTRANS_X].roundToInt().toFloat() else values[Matrix.MTRANS_X]
        val ty = if (untransformed) values[Matrix.MTRANS_Y].roundToInt().toFloat() else values[Matrix.MTRANS_Y]
        if (view.pivotX != 0f) view.pivotX = 0f
        if (view.pivotY != 0f) view.pivotY = 0f
        if (view.translationX != tx) view.translationX = tx
        if (view.translationY != ty) view.translationY = ty
        if (view.rotation != deg) view.rotation = deg
        if (view.scaleX != sx) view.scaleX = sx
        if (view.scaleY != sy) view.scaleY = sy
    }

    /** Reset transform properties for a newly laid-out or reused hosted view. */
    fun reset(view: View) {
        if (view.translationX != 0f) view.translationX = 0f
        if (view.translationY != 0f) view.translationY = 0f
        if (view.rotation != 0f) view.rotation = 0f
        if (view.scaleX != 1f) view.scaleX = 1f
        if (view.scaleY != 1f) view.scaleY = 1f
    }

    /** Move a hidden, unplaced, or pooled hosted view off-window without changing its visibility. */
    fun park(view: View, w: Int) {
        val off = -(w + 100000f)
        if (view.translationX != off) view.translationX = off
        if (view.translationY != 0f) view.translationY = 0f
        if (view.rotation != 0f) view.rotation = 0f
        if (view.scaleX != 1f) view.scaleX = 1f
        if (view.scaleY != 1f) view.scaleY = 1f
    }

    /** Record [view] through [drawChild] even when translated or transformed so `updateDisplayListIfDirty` clears
     * `PFLAG_INVALIDATED` for subsequent invalidations. Returns false if the view matrix is singular. */
    fun drawChildLocal(c: Canvas, view: View, drawChild: (Canvas) -> Unit): Boolean {
        val m = view.matrix
        val hasMatrix = !m.isIdentity
        if (hasMatrix && !m.invert(inverse)) return false
        val save = c.save()
        if (hasMatrix) c.concat(inverse)
        if (view.left != 0 || view.top != 0) c.translate(-view.left.toFloat(), -view.top.toFloat())
        drawChild(c)
        c.restoreToCount(save)
        return true
    }
}
