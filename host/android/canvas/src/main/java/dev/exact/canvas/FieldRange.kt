package dev.exact.canvas

import android.graphics.Path
import android.graphics.RectF
import android.os.Build
import android.text.InputType
import android.text.Layout
import android.text.StaticLayout
import android.text.TextDirectionHeuristics
import android.text.TextPaint
import android.text.method.PasswordTransformationMethod
import android.view.inputmethod.BaseInputConnection
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Thread-safe `rangeFrame` geometry snapshots for Android-hosted [FieldText] views
 * (LLP 1114.007 D7, #2787 item 3).
 *
 * Captured on the UI thread in O(1) whenever a field is laid out, drawn, scrolled,
 * repositioned or about to report an edit, and read synchronously from exact2's thread
 * without blocking on the UI looper. Every computed offset cross-checks against the
 * live [Layout]'s own caret position captured on the UI thread so a layout mismatch
 * answers unavailable rather than returning a wrong rectangle.
 */
internal object FieldRange {
    private const val PASSWORD_BIT = 2
    private const val PLACED_BIT = 1
    private const val DRIFT_TOLERANCE_PX = 1.5f

    internal class Snapshot(
        val generation: Int,
        val value: String,
        val multiline: Boolean,
        val paint: TextPaint,
        val layoutWidth: Int,
        val alignment: Layout.Alignment,
        val rtl: Boolean,
        val spacingAdd: Float,
        val spacingMult: Float,
        val includeFontPadding: Boolean,
        val fallbackLineSpacing: Boolean,
        val originX: Float,
        val originY: Float,
        val line0Baseline: Int,
        val ascent: Float,
        val descent: Float,
        val anchorOffset: Int,
        val anchorX: Float,
        val endX: Float,
        val look: IntArray?,
    ) {
        /**
         * Measure UTF-16 range `[start, end]` into [out] (`[x, y, width, height]` in reader
         * viewport pixels). Returns `false` when the range is invalid or fails verification.
         */
        fun measure(start: Int, end: Int, out: FloatArray): Boolean {
            if (out.size < 4 || start < 0 || start > end || end > value.length) return false
            val textHeight = descent - ascent
            if (!(textHeight > 0f) || !textHeight.isFinite()) return false
            if (!multiline && start == end && (start == anchorOffset || start == value.length)) {
                val x = originX + if (start == anchorOffset) anchorX else endX
                val y = originY + line0Baseline + ascent
                return emit(x, y, 0f, textHeight, out)
            }
            val dir = if (rtl) TextDirectionHeuristics.RTL else TextDirectionHeuristics.LTR
            val builder = StaticLayout.Builder.obtain(value, 0, value.length, paint, max(1, layoutWidth))
                .setAlignment(alignment)
                .setTextDirection(dir)
                .setLineSpacing(spacingAdd, spacingMult)
                .setIncludePad(includeFontPadding)
                .setMaxLines(if (multiline) Int.MAX_VALUE else 1)
            if (Build.VERSION.SDK_INT >= 28) {
                builder.setUseLineSpacingFromFallbacks(fallbackLineSpacing)
            }
            val layout = builder.build()
            if (layout.lineCount <= 0) return false
            // Verify the off-thread layout agrees with the live EditText layout's anchor caret
            // (and first-line baseline on multiline fields).
            val checkX = layout.getPrimaryHorizontal(anchorOffset)
            if (!checkX.isFinite() || abs(checkX - anchorX) > DRIFT_TOLERANCE_PX) return false
            if (multiline && abs(layout.getLineBaseline(0) - line0Baseline) > DRIFT_TOLERANCE_PX) return false
            if (start == end) {
                val line = layout.getLineForOffset(start)
                val x = originX + layout.getPrimaryHorizontal(start)
                val baseline = if (!multiline) line0Baseline else layout.getLineBaseline(line)
                val y = originY + baseline + ascent
                return emit(x, y, 0f, textHeight, out)
            }
            val firstLine = layout.getLineForOffset(start)
            val lastLine = layout.getLineForOffset(end)
            val path = Path()
            val bounds = RectF()
            var minX = Float.POSITIVE_INFINITY
            var minY = Float.POSITIVE_INFINITY
            var maxX = Float.NEGATIVE_INFINITY
            var maxY = Float.NEGATIVE_INFINITY
            var any = false
            for (line in firstLine..lastLine) {
                val lineStart = layout.getLineStart(line)
                var lineEnd = layout.getLineEnd(line)
                if (lineEnd > lineStart && value[lineEnd - 1] == '\n') lineEnd--
                val lo = max(start, lineStart)
                val hi = min(end, lineEnd)
                if (lo >= hi) continue
                path.reset()
                layout.getSelectionPath(lo, hi, path)
                path.computeBounds(bounds, true)
                if (bounds.right <= bounds.left) {
                    val a = layout.getPrimaryHorizontal(lo)
                    val b = layout.getPrimaryHorizontal(hi)
                    bounds.left = min(a, b)
                    bounds.right = max(a, b)
                }
                val baseline = if (!multiline) line0Baseline else layout.getLineBaseline(line)
                val top = originY + baseline + ascent
                val bottom = originY + baseline + descent
                minX = min(minX, originX + bounds.left)
                maxX = max(maxX, originX + bounds.right)
                minY = min(minY, top)
                maxY = max(maxY, bottom)
                any = true
            }
            if (!any) {
                // Range contains only line-break characters: measure zero-width caret at firstLine's end.
                val x = originX + layout.getLineRight(firstLine)
                val baseline = if (!multiline) line0Baseline else layout.getLineBaseline(firstLine)
                val y = originY + baseline + ascent
                return emit(x, y, 0f, textHeight, out)
            }
            return emit(minX, minY, max(0f, maxX - minX), maxY - minY, out)
        }

        private fun emit(x: Float, y: Float, w: Float, h: Float, out: FloatArray): Boolean {
            if (!x.isFinite() || !y.isFinite() || !w.isFinite() || !h.isFinite() || w < 0f || h <= 0f) {
                return false
            }
            out[0] = x
            out[1] = y
            out[2] = w
            out[3] = h
            return true
        }
    }

    /**
     * Capture an immutable snapshot of [f] on the UI thread, reusing [previous]'s copied
     * [TextPaint] when the field's style words have not changed. Returns `null` when [f]
     * is unplaced, composing, masked, numeric, or has no layout yet.
     */
    fun capture(f: Fields.Field, previous: Snapshot?): Snapshot? {
        if (f.flags and PLACED_BIT == 0 || f.w <= 0 || f.h <= 0) return null
        if (f.composing) return null
        val look = f.look
        if (look != null && look.isNotEmpty() && look[0] and PASSWORD_BIT != 0) return null
        val view = f.text
        if (view.transformationMethod is PasswordTransformationMethod) return null
        if (f.rawInputType and InputType.TYPE_MASK_CLASS == InputType.TYPE_CLASS_NUMBER) return null
        val editable = view.text
        if (editable != null && BaseInputConnection.getComposingSpanStart(editable) >= 0) return null
        val layout = view.layout ?: return null
        if (layout.lineCount <= 0) return null
        val b0 = view.baseline
        if (b0 < 0) return null
        val value = editable?.toString() ?: ""
        val layoutLen = layout.text.length
        if (layoutLen != value.length) return null
        val line0Baseline = layout.getLineBaseline(0)
        val topOffset = (b0 - line0Baseline).toFloat()
        val originX = f.atX + view.compoundPaddingLeft - view.scrollX
        val originY = f.atY + topOffset - view.scrollY
        val anchorOffset = ordered(view.selectionStart, view.selectionEnd).first.coerceIn(0, value.length)
        val anchorX = layout.getPrimaryHorizontal(anchorOffset)
        val endX = if (anchorOffset == value.length) anchorX else layout.getPrimaryHorizontal(value.length)
        if (!anchorX.isFinite() || !endX.isFinite()) return null
        val fm = view.paint.fontMetrics
        val paint = if (previous != null && previous.look != null && look != null && previous.look === look) {
            previous.paint
        } else {
            TextPaint(view.paint)
        }
        return Snapshot(
            generation = f.generation,
            value = value,
            multiline = f.multiline,
            paint = paint,
            layoutWidth = layout.width,
            alignment = layout.alignment,
            rtl = layout.getParagraphDirection(0) == Layout.DIR_RIGHT_TO_LEFT,
            spacingAdd = view.lineSpacingExtra,
            spacingMult = view.lineSpacingMultiplier,
            includeFontPadding = view.includeFontPadding,
            fallbackLineSpacing = Build.VERSION.SDK_INT >= 28 && view.isFallbackLineSpacing,
            originX = originX,
            originY = originY,
            line0Baseline = line0Baseline,
            ascent = fm.ascent,
            descent = fm.descent,
            anchorOffset = anchorOffset,
            anchorX = anchorX,
            endX = endX,
            look = look,
        )
    }
}
