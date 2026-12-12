package dev.exact.canvas

import android.content.Context
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Path
import android.view.View
import kotlin.math.roundToInt

/**
 * Local port geometry, local-to-viewport-pixel affine matrix, and viewport clip
 * for a scroller painted under a non-identity linear transform (`presenter/scrollers.rs`,
 * `TRANSFORM_FLAG`).
 */
internal class PortTransform {
    var localW = 0f; var localH = 0f
    var sx = 1f; var kx = 0f; var ox = 0f
    var ky = 0f; var sy = 1f; var oy = 0f
    var clipX = 0f; var clipY = 0f; var clipW = -1f; var clipH = -1f
    private val values = FloatArray(9)

    fun read(w: IntArray, at: Int): Boolean {
        val nw = f(w[at]); val nh = f(w[at + 1])
        val nsx = f(w[at + 2]); val nkx = f(w[at + 3]); val nox = f(w[at + 4])
        val nky = f(w[at + 5]); val nsy = f(w[at + 6]); val noy = f(w[at + 7])
        val ncx = f(w[at + 8]); val ncy = f(w[at + 9]); val ncw = f(w[at + 10]); val nch = f(w[at + 11])
        val changed = localW != nw || localH != nh || sx != nsx || kx != nkx || ox != nox ||
            ky != nky || sy != nsy || oy != noy || clipX != ncx || clipY != ncy || clipW != ncw || clipH != nch
        localW = nw; localH = nh
        sx = nsx; kx = nkx; ox = nox; ky = nky; sy = nsy; oy = noy
        clipX = ncx; clipY = ncy; clipW = ncw; clipH = nch
        return changed
    }

    fun offset(dx: Float, dy: Float) {
        ox += dx
        oy += dy
        if (clipW >= 0f) {
            clipX += dx
            clipY += dy
        }
    }

    fun fillMatrix(out: Matrix) {
        values[0] = sx; values[1] = kx; values[2] = ox
        values[3] = ky; values[4] = sy; values[5] = oy
        values[6] = 0f; values[7] = 0f; values[8] = 1f
        out.setValues(values)
    }

    private fun f(bits: Int) = java.lang.Float.intBitsToFloat(bits)
}

/** Update [s]'s transformed port record from a scroller statement; whether the transform changed. */
internal fun updatePortTransform(s: Scrolling.Scroller, w: IntArray, at: Int, hasTransform: Boolean): Boolean {
    if (!hasTransform) {
        if (s.portTransform == null) return false
        s.portTransform = null
        return true
    }
    val existing = s.portTransform
    if (existing != null) return existing.read(w, at)
    val tf = PortTransform()
    tf.read(w, at)
    s.portTransform = tf
    return true
}

/**
 * One axis's scroll indicator: a scrollbar-thick strip along its scroller's edge that draws only the theme's
 * scrollbar, so [awakenScrollBars] and fade frames damage only that edge strip rather than the whole viewport.
 * Under a turned, scaled, reflected or sheared scroller port, the strip is placed along the transformed edge
 * via [View.setAnimationMatrix] and clipped to the scroller's viewport clip in local coordinates.
 */
internal class ScrollIndicator(context: Context) : View(context, null, 0, R.style.ExactScrollbars) {
    var rangeX = 0; var rangeY = 0; var atX = 0; var atY = 0
    var extentX = 0; var extentY = 0
    var vertical = true
    private val barMatrix = Matrix()
    private val invMatrix = Matrix()
    private val appliedMatrix = Matrix()
    private var hasMatrix = false
    internal val clipPath = Path()
    internal var hasClip = false
        private set
    private val clipPts = FloatArray(8)
    private val appliedClip = FloatArray(8)
    init { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
    override fun computeVerticalScrollRange() = rangeY
    override fun computeVerticalScrollOffset() = atY
    override fun computeVerticalScrollExtent() = extentY
    override fun computeHorizontalScrollRange() = rangeX
    override fun computeHorizontalScrollOffset() = atX
    override fun computeHorizontalScrollExtent() = extentX
    internal fun stripThickness(vertical: Boolean): Int =
        maxOf(if (vertical) verticalScrollbarWidth else horizontalScrollbarHeight, scrollBarSize).coerceAtLeast(1)
    fun wake() { awakenScrollBars() }

    override fun draw(canvas: Canvas) {
        if (hasClip) {
            val save = canvas.save()
            canvas.clipPath(clipPath)
            super.draw(canvas)
            canvas.restoreToCount(save)
        } else {
            super.draw(canvas)
        }
    }

    /** Size and place this indicator on [s]'s port, [w] by [h], and update its range and offset; whether anything changed. */
    fun fit(view: ExactView, s: Scrolling.Scroller, w: Int, h: Int, vertical: Boolean): Boolean {
        val oldV = this.vertical; val oldW = width; val oldH = height
        val oldRx = rangeX; val oldRy = rangeY; val oldEx = extentX; val oldEy = extentY
        val oldAx = atX; val oldAy = atY
        this.vertical = vertical
        isVerticalScrollBarEnabled = vertical
        isHorizontalScrollBarEnabled = !vertical
        val strip = minOf(if (vertical) w else h, stripThickness(vertical))
        sizeOverlayView(this, if (vertical) strip else w, if (vertical) h else strip)
        val moved = place(view, s)
        rangeX = if (!vertical) (s.maxX - s.minX + w).roundToInt() else 0
        rangeY = if (vertical) (s.maxY - s.minY + h).roundToInt() else 0
        extentX = if (!vertical) w else 0
        extentY = if (vertical) h else 0
        atX = (s.at(true) - s.minX).roundToInt(); atY = (s.at(false) - s.minY).roundToInt()
        return moved || oldV != vertical || oldW != width || oldH != height ||
            oldRx != rangeX || oldRy != rangeY || oldEx != extentX || oldEy != extentY || oldAx != atX || oldAy != atY
    }

    fun place(view: ExactView, s: Scrolling.Scroller): Boolean {
        val tf = s.portTransform
        if (tf == null) {
            var changed = false
            if (hasMatrix) { setAnimationMatrix(null); hasMatrix = false; changed = true }
            if (hasClip) { clipPath.reset(); hasClip = false; changed = true }
            val tx = if (vertical && view.layoutDirection != View.LAYOUT_DIRECTION_RTL) {
                view.left + s.port.right - width
            } else {
                view.left + s.port.left
            }
            val ty = if (vertical) view.top + s.port.top else view.top + s.port.bottom - height
            if (translationX != tx) { translationX = tx; changed = true }
            if (translationY != ty) { translationY = ty; changed = true }
            return changed
        }
        var changed = false
        val dx = if (vertical && view.layoutDirection != View.LAYOUT_DIRECTION_RTL) tf.localW - width else 0f
        val dy = if (vertical) 0f else tf.localH - height
        tf.fillMatrix(barMatrix)
        barMatrix.preTranslate(dx, dy)
        if (tf.clipW >= 0f) {
            if (barMatrix.invert(invMatrix)) {
                val l = tf.clipX; val t = tf.clipY; val r = l + tf.clipW; val b = t + tf.clipH
                clipPts[0] = l; clipPts[1] = t; clipPts[2] = r; clipPts[3] = t
                clipPts[4] = r; clipPts[5] = b; clipPts[6] = l; clipPts[7] = b
                invMatrix.mapPoints(clipPts)
                if (!hasClip || !clipPts.contentEquals(appliedClip)) {
                    System.arraycopy(clipPts, 0, appliedClip, 0, 8)
                    clipPath.reset()
                    clipPath.moveTo(clipPts[0], clipPts[1])
                    clipPath.lineTo(clipPts[2], clipPts[3])
                    clipPath.lineTo(clipPts[4], clipPts[5])
                    clipPath.lineTo(clipPts[6], clipPts[7])
                    clipPath.close()
                    hasClip = true
                    changed = true
                }
            } else {
                if (!hasClip || !clipPath.isEmpty) {
                    clipPath.reset()
                    hasClip = true
                    changed = true
                }
            }
        } else if (hasClip) {
            clipPath.reset()
            hasClip = false
            changed = true
        }
        barMatrix.postTranslate(view.left.toFloat(), view.top.toFloat())
        if (translationX != 0f) { translationX = 0f; changed = true }
        if (translationY != 0f) { translationY = 0f; changed = true }
        if (!hasMatrix || barMatrix != appliedMatrix) {
            appliedMatrix.set(barMatrix)
            hasMatrix = true
            setAnimationMatrix(Matrix(barMatrix))
            changed = true
        }
        return changed
    }
}

internal fun showIndicators(view: ExactView, s: Scrolling.Scroller, rescale: () -> Unit) {
    if (s.barless) return
    val parent = view.parent as? android.view.ViewGroup ?: return
    if (s.port.width() <= 0f || s.port.height() <= 0f) return
    val w = (s.portTransform?.localW ?: s.port.width()).roundToInt()
    val h = (s.portTransform?.localH ?: s.port.height()).roundToInt()
    if (w <= 0 || h <= 0) return
    val hasX = s.flags and 1 != 0
    val hasY = s.flags and 2 != 0
    if (!hasX && !hasY) { s.clearBar(); return }
    val b = s.bar ?: ScrollIndicator(view.context).also { s.bar = it; attachIndicator(s, parent, it) }
    rescale(); b.fit(view, s, w, h, hasY); b.wake()
    if (hasX && hasY) {
        val bh = s.barH ?: ScrollIndicator(view.context).also { s.barH = it; attachIndicator(s, parent, it) }
        rescale(); bh.fit(view, s, w, h, vertical = false); bh.wake()
    } else {
        s.barH?.let { s.overlay?.remove(it); s.barH = null }
    }
}

internal fun reframeIndicators(view: ExactView, s: Scrolling.Scroller, rescale: () -> Unit) {
    if (s.port.width() <= 0f || s.port.height() <= 0f) return s.clearBar()
    val w = (s.portTransform?.localW ?: s.port.width()).roundToInt()
    val h = (s.portTransform?.localH ?: s.port.height()).roundToInt()
    if (w <= 0 || h <= 0) return s.clearBar()
    s.bar?.let { rescale(); if (it.fit(view, s, w, h, it.vertical)) it.invalidate() }
    s.barH?.let { rescale(); if (it.fit(view, s, w, h, it.vertical)) it.invalidate() }
}

private fun attachIndicator(s: Scrolling.Scroller, parent: android.view.ViewGroup, decoration: View) {
    val overlay = parent.overlay
    s.overlay = overlay
    overlay.add(decoration)
}

internal fun sizeOverlayView(v: View, width: Int, height: Int) {
    if (v.width == width && v.height == height) return
    v.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
        View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
    v.layout(0, 0, width, height)
}
