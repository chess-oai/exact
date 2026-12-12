package dev.exact.canvas

import android.view.MotionEvent
import kotlin.math.abs

/** The first sample beyond the per-axis touch slop, measured in view pixels. */
internal class Crossing private constructor(
    val sampleIndex: Int,
    val dx: Float,
    val dy: Float,
    val sideways: Boolean,
    val tie: Boolean,
    private val overrideWord: Int = 0,
) {
    val dxSign get() = signOf(dx)
    val dySign get() = signOf(dy)
    val axis get() = if (sideways) TouchPolicy.X else TouchPolicy.Y

    /** Physical scroll direction bit along the leading axis (0 if that delta has no sign). */
    fun directionMask(): Int = axisDirection(sideways, if (sideways) dxSign else dySign)

    /** A later axis can choose ownership after the leading axis had no taker. */
    fun onAxes(axes: Int, slop: Float): Crossing? = when {
        axes == TouchPolicy.ALL -> this
        !dx.isFinite() || !dy.isFinite() -> null
        axes == TouchPolicy.X && abs(dx) > slop -> Crossing(sampleIndex, dx, dy, true, false)
        axes == TouchPolicy.Y && abs(dy) > slop -> Crossing(sampleIndex, dx, dy, false, false)
        else -> null
    }

    val word: Int get() =
        if (overrideWord != 0) overrideWord
        else directionMask().takeIf { it != 0 }?.let { it or (if (tie || dx.isNaN() || dy.isNaN()) 16 else 0) } ?: axis

    fun unowned(): Crossing {
        check(directionMask() != 0)
        return Crossing(sampleIndex, dx, dy, sideways, tie, overrideWord = UNOWNED)
    }

    fun disarm(): Crossing = Crossing(sampleIndex, dx, dy, sideways, tie, overrideWord = DISARM)

    fun wordAt(sample: Int): Int = if (sampleIndex == sample) word else 0

    companion object {
        // Native.touch's crossing word, independently of the Native.under claim word.
        const val UNOWNED = 1 shl 5
        const val DISARM = 1 shl 6

        fun of(originX: Float, originY: Float, x: Float, y: Float, slop: Float): Crossing? =
            of(originX, originY, slop, 1, { x }, { y })

        /** The current sample follows any history. A tie is vertical for scroll arbitration. */
        inline fun of(
            originX: Float,
            originY: Float,
            slop: Float,
            sampleCount: Int,
            xAt: (Int) -> Float,
            yAt: (Int) -> Float,
            axes: Int = TouchPolicy.ALL,
            start: Int = 0,
        ): Crossing? {
            check(slop.isFinite() && slop >= 0f)
            check(sampleCount > 0)
            if (axes == 0) return null
            for (index in start until sampleCount) {
                val dx = xAt(index) - originX
                val dy = yAt(index) - originY
                val ax = abs(dx)
                val ay = abs(dy)
                if (ax > slop || ay > slop) {
                    Crossing(index, dx, dy, ax > ay, ax == ay).onAxes(axes, slop)?.let { return it }
                }
            }
            return null
        }

        /** Physical scroll direction for a signed finger delta along [sideways] (Pointer Events Level 4). */
        fun axisDirection(sideways: Boolean, deltaSign: Int): Int =
            if (sideways) {
                if (deltaSign > 0) TouchPolicy.LEFT else if (deltaSign < 0) TouchPolicy.RIGHT else 0
            } else {
                if (deltaSign > 0) TouchPolicy.UP else if (deltaSign < 0) TouchPolicy.DOWN else 0
            }

        private fun signOf(d: Float): Int = if (d > 0f) 1 else if (d < 0f) -1 else 0
    }
}

internal fun MotionEvent.sampleX(pointerIndex: Int, sample: Int): Float =
    if (sample < historySize) getHistoricalX(pointerIndex, sample) else getX(pointerIndex)

internal fun MotionEvent.sampleY(pointerIndex: Int, sample: Int): Float =
    if (sample < historySize) getHistoricalY(pointerIndex, sample) else getY(pointerIndex)

/** The down-time claims in word 0 of [Native.under], defined by `Presenter::reader_under`. */
internal data class TouchPolicy(val flags: Int) {
    val claims: Int get() = flags and ALL
    val yields: Int get() = (flags ushr YIELD_SHIFT) and ALL
    val sheet: Boolean get() = flags and SHEET != 0
    val sheetUp: Boolean get() = flags and SHEET_UP != 0
    val sheetDown: Boolean get() = flags and SHEET_DOWN != 0
    val hasNestedSheet: Boolean get() = flags and NESTED_SHEET != 0
    val arrange: Boolean get() = flags and ARRANGE != 0
    val pinches: Boolean get() = flags and PINCHES != 0
    val anyClaim: Boolean get() = claims != 0 || sheet || sheetUp || sheetDown

    /** Clear gesture claims after exact2 released the contact (e.g. a declined pinch pair). */
    fun withoutClaims(): TouchPolicy = TouchPolicy(flags and CLAIM_BITS.inv())

    private val pageClaims get() = claims and (if (sheet) X else ALL)

    private fun sheetClaims(dir: Int): Boolean =
        sheet && dir and X == 0 || when (dir) {
            DOWN -> sheetUp
            UP -> sheetDown
            0 -> sheetUp || sheetDown
            else -> false
        }

    /** A nested sheet can scroll with its list while the page's vertical claims still hold. */
    fun blocksScroll(dir: Int, sharedSheet: Boolean): Boolean =
        pageClaims and (if (dir == 0) Y else dir) != 0 || !sharedSheet && sheetClaims(dir)

    /** Rule P (LLP 1057.001 §2) leaves the other axis open when this crossing has no owner. */
    fun decideScroll(crossing: Crossing, hasX: Boolean, hasY: Boolean, hasSheet: Boolean): Int {
        val across = crossing.sideways
        val dir = crossing.directionMask()
        if (blocksScroll(dir, !across && hasSheet)) return DECIDE_THEIRS
        if (crossing.dx.isFinite() && crossing.dy.isFinite() && if (across) hasX else hasY) {
            return if (across) DECIDE_HORIZONTAL else DECIDE_VERTICAL
        }
        return DECIDE_WATCH
    }

    /** Arbitrate a lift crossing across the batch with Rule P without starting a scroll. */
    fun decideLift(
        first: Crossing,
        openAxes: Int,
        slop: Float,
        hasX: Boolean,
        hasY: Boolean,
        hasSheet: Boolean,
        nextSample: (start: Int, axes: Int) -> Crossing?,
    ): Crossing {
        var axes = openAxes
        var unowned: Crossing? = null
        var sample: Crossing? = first
        while (sample != null) {
            val h = sample.sampleIndex
            for (attempt in 0..1) {
                val c = sample.onAxes(axes, slop) ?: break
                when (decideScroll(c, hasX, hasY, hasSheet)) {
                    DECIDE_THEIRS -> return c
                    DECIDE_HORIZONTAL, DECIDE_VERTICAL -> return c.disarm()
                }
                if (c.directionMask() == 0 || !c.dx.isFinite() || !c.dy.isFinite()) break
                if (unowned == null) unowned = c.unowned()
                axes = axes and c.axis.inv()
            }
            sample = nextSample(h + 1, axes)
        }
        return unowned ?: first
    }

    /** Hosted axes can keep yieldable claims. A view that keeps the drag also gets it over a sheet (LLP 1133.008 D8). */
    fun claimsHosted(crossing: Crossing, kept: Boolean, axes: Int): Boolean {
        val dir = crossing.directionMask()
        val axis = if (crossing.sideways) NativeModule.DRAG_HORIZONTAL else NativeModule.DRAG_VERTICAL
        // An unordered sample can preserve a vertical claim without awarding a horizontal drag.
        val mask = if (dir == 0 && !crossing.sideways) Y else dir
        val hit = pageClaims and mask
        return hit and (if (axes and axis == 0) ALL else yields.inv()) != 0 ||
            !crossing.sideways && !kept && sheetClaims(dir)
    }

    companion object {
        const val LEFT = 1 shl 0
        const val RIGHT = 1 shl 1
        const val UP = 1 shl 2
        const val DOWN = 1 shl 3
        const val X = LEFT or RIGHT
        const val Y = UP or DOWN
        const val ALL = X or Y
        const val YIELD_SHIFT = 4
        const val SHEET = 1 shl 8
        const val SHEET_UP = 1 shl 9
        const val SHEET_DOWN = 1 shl 10
        const val NESTED_SHEET = 1 shl 11
        const val ARRANGE = 1 shl 12
        const val PINCHES = 1 shl 13
        const val DECIDE_WATCH = 0
        const val DECIDE_THEIRS = 1
        const val DECIDE_HORIZONTAL = 2
        const val DECIDE_VERTICAL = 3
        private const val CLAIM_BITS = ALL or (ALL shl YIELD_SHIFT) or SHEET or SHEET_UP or SHEET_DOWN

        val NONE = TouchPolicy(0)

        fun decode(word0: Int): TouchPolicy = TouchPolicy(word0)

        fun yieldsOf(mask: Int): Int = (mask and ALL) shl YIELD_SHIFT
    }
}
