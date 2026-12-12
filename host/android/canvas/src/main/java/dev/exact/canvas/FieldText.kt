package dev.exact.canvas

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RenderNode
import android.graphics.Typeface
import android.os.Build
import android.os.Looper
import android.text.InputFilter
import android.text.InputType
import android.text.StaticLayout
import android.text.TextWatcher
import android.util.Log
import android.util.TypedValue
import android.view.Choreographer
import android.view.ContextThemeWrapper
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.view.WindowInsets
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputMethodManager
import android.view.inputmethod.TextAttribute
import android.widget.EditText
import android.widget.FrameLayout
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt


/**
 * The framework's own [EditText], as a hosted field uses it (LLP 1115.001 D8): nothing of it is replaced, and it
 * says when its selection moves, which no listener of the class tells.
 */
internal class FieldText(context: Context) : EditText(unadjusted(context)) {
    var selected: ((Int, Int) -> Unit)? = null
    var scrolled: ((Int, Int) -> Unit)? = null
    private var preventFocusScroll = false
    // TextView's own pre-draw callback is only registered when it needs to move its caret.
    private val finishFocusScroll = ViewTreeObserver.OnPreDrawListener {
        stopPreventingFocusScroll()
        true
    }

    private fun stopPreventingFocusScroll() {
        if (!preventFocusScroll) return
        viewTreeObserver.removeOnPreDrawListener(finishFocusScroll)
        preventFocusScroll = false
    }

    fun takeFocus(preventScroll: Boolean): Boolean {
        stopPreventingFocusScroll()
        preventFocusScroll = preventScroll
        val took = requestFocus()
        if (preventFocusScroll && took && isAttachedToWindow) {
            viewTreeObserver.addOnPreDrawListener(finishFocusScroll)
        } else {
            stopPreventingFocusScroll()
        }
        return took
    }

    override fun requestRectangleOnScreen(rectangle: Rect, immediate: Boolean): Boolean =
        !preventFocusScroll && super.requestRectangleOnScreen(rectangle, immediate)

    override fun onFocusChanged(focused: Boolean, direction: Int, previouslyFocusedRect: Rect?) {
        if (!focused) stopPreventingFocusScroll()
        super.onFocusChanged(focused, direction, previouslyFocusedRect)
    }

    override fun onDetachedFromWindow() {
        stopPreventingFocusScroll()
        super.onDetachedFromWindow()
    }

    /** The node the field is ([Fields.make]). */
    var node = 0
    /** Whether its own node takes drops, as exact2 last told it: its `EditText` then marks no drop place under a drag. */
    var ownsDrops = false
    /** Whether it takes no touch and no focus (disabled, or covered), as exact2 last told it. */
    var inert = false
    /** Whether the field is multiline (`MULTILINE`), preserved even when read-only clears `inputType` to `TYPE_NULL`. */
    var multiline = false
    /** Whether Material paints this field's placeholder as its floating label (`FLOATED_LABEL`), so
     * `EditText` keeps its hint string for TalkBack without drawing a duplicate placeholder line. */
    var floatedLabel = false

    /** A drag over the field (LLP 1094.001 D2): the root tells exact2 where it is and may take it ([DragIn.field]);
     * a drop the field takes itself sends the nodes under the drag their leave. */
    override fun onDragEvent(event: android.view.DragEvent): Boolean {
        val drags = generateSequence(parent) { it.parent }.firstNotNullOfOrNull { (it as? Root)?.drags } ?: return super.onDragEvent(event)
        drags.field(this, event)?.let { return it }
        val took = super.onDragEvent(event)
        if (event.action == android.view.DragEvent.ACTION_DROP) drags.fieldDropped()
        return took
    }

    override fun onScrollChanged(x: Int, y: Int, oldX: Int, oldY: Int) {
        super.onScrollChanged(x, y, oldX, oldY)
        scrolled?.invoke(x, y)
    }
    /** `x_log_fields=1`: what the keyboard asks of the field's input connection, to the log. Its composition is
     * between it and the field, and shows nowhere else. */
    var heard: ((String) -> Unit)? = null
    /** The keyboard changed the field through its input connection. Its composition may have begun or ended with no
     * change of text or selection (the keyboard marking a word the caret entered, or finishing what is marked as it
     * stands), which no listener of the class tells. */
    var asked: (() -> Unit)? = null
    /** The keyboard is about to change the field through its input connection: true when it marks text to compose
     * (`setComposingText`, `setComposingRegion`). */
    var editing: ((Boolean) -> Unit)? = null
    /** Where the field stands in the accessibility tree the reader answers with ([Access], LLP 1115.001 D13), and
     * what its author named it; null while that tree does not have it. The field reports itself, as any `EditText`
     * does: this only says where, and by what name. */
    var stand: Access.Stand? = null
    /** Keyboard hint override for `EditorInfo.inputType` when `inputmode` asks for a keypad on a text field. */
    var imeInputType: Int? = null
    /** Composed text-decoration paint (bit 0 underline, bit 1 line-through), with independent
     * underline and line-through strokes so an in-flow ancestor's line composes with the field's
     * own line, drawn in `onDraw` so selection and composing spans in `editableText` are never
     * disturbed. A `currentcolor` line takes the ink of what the field shows (value or placeholder). */
    var decorationLine = 0
    var decorationStyle = 0
    var decorationColor = 0
    var decorationCurrentColor = false
    var decorationThickness = 0f
    var strikeStyle = 0
    var strikeColor = 0
    var strikeCurrentColor = false
    var strikeThickness = 0f
    /** The field's `text-underline-offset` below the baseline in pixels; null sets the underline at the font's
     * underline position. */
    var underlineOffset: Float? = null
    private val decorationPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val decorationClip = android.graphics.Rect()
    private val wavyPath = Path()

    override fun onDraw(canvas: Canvas) {
        if (decorationLine and 1 != 0) {
            if (layout == null) onPreDraw()
            drawDecoration(canvas, underline = true)
        }
        super.onDraw(canvas)
        if (decorationLine and 2 != 0) drawDecoration(canvas, underline = false)
    }

    private fun drawDecoration(canvas: Canvas, underline: Boolean) {
        val style = if (underline) decorationStyle else strikeStyle
        val rawColor = if (underline) decorationColor else strikeColor
        val useCurrent = if (underline) decorationCurrentColor else strikeCurrentColor
        val rawThickness = if (underline) decorationThickness else strikeThickness
        val shown = if (text.isNullOrEmpty()) currentHintTextColor else currentTextColor
        val color = if (useCurrent) shown else rawColor
        if (color ushr 24 == 0) return
        val b0 = baseline
        if (b0 < 0) return
        if (!canvas.getClipBounds(decorationClip)) return
        val fallback = max(1f, textSize / 16f)
        val t = when {
            rawThickness > 0f && rawThickness.isFinite() -> rawThickness
            Build.VERSION.SDK_INT >= 29 && paint.underlineThickness > 0f -> paint.underlineThickness
            else -> fallback
        }
        val offset = underlineOffset
        val dy = if (underline) {
            // CSS Text Decoration 4 §2.5: the offset is the line's top, below the baseline.
            if (offset != null) offset + t * 0.5f
            else if (Build.VERSION.SDK_INT >= 29 && paint.underlinePosition > 0f) paint.underlinePosition else max(1f, textSize * 0.12f)
        } else {
            if (Build.VERSION.SDK_INT >= 29 && paint.strikeThruPosition != 0f) paint.strikeThruPosition else (paint.fontMetrics.ascent + paint.fontMetrics.descent) * 0.35f
        }
        val (above, below) = when (style) {
            1 -> {
                val step = t + max(1f, t)
                if (underline) (t * 0.5f) to (step + t * 0.5f) else (step * 0.5f + t * 0.5f) to (step * 0.5f + t * 0.5f)
            }
            4 -> {
                val reach = max(1f, t * 1.25f) + t * 0.5f
                reach to reach
            }
            else -> (t * 0.5f) to (t * 0.5f)
        }
        val clipLeft = decorationClip.left.toFloat()
        val clipTop = decorationClip.top.toFloat()
        val clipRight = decorationClip.right.toFloat()
        val clipBottom = decorationClip.bottom.toFloat()
        val contentLeft = compoundPaddingLeft.toFloat()
        if (!text.isNullOrEmpty()) {
            val l = layout ?: return
            val topOffset = (b0 - l.getLineBaseline(0)).toFloat()
            drawLines(canvas, l, topOffset, dy, above, below, t, color, style, underline, contentLeft, clipLeft, clipTop, clipRight, clipBottom)
        } else if (!hint.isNullOrEmpty() && !floatedLabel) {
            val lines = hintLines() ?: return
            // Where `TextView` draws its placeholder: below the top padding, by the field's vertical gravity.
            val room = measuredHeight - compoundPaddingTop - compoundPaddingBottom
            val top = (extendedPaddingTop + when (gravity and Gravity.VERTICAL_GRAVITY_MASK) {
                Gravity.TOP -> 0
                Gravity.BOTTOM -> max(0, room - lines.height)
                else -> max(0, (room - lines.height) / 2)
            }).toFloat()
            drawLines(canvas, lines, top, dy, above, below, t, color, style, underline, contentLeft, clipLeft, clipTop, clipRight, clipBottom)
        }
    }

    /** Strokes only the lines of [l] whose decoration vertical span intersects `[clipTop, clipBottom]`. */
    private fun drawLines(
        canvas: Canvas, l: android.text.Layout, originY: Float, dy: Float,
        above: Float, below: Float, t: Float, color: Int, style: Int, underline: Boolean,
        contentLeft: Float, clipLeft: Float, clipTop: Float, clipRight: Float, clipBottom: Float,
    ) {
        val count = l.lineCount
        if (count <= 0) return
        var lo = 0
        var hi = count
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (originY + l.getLineBaseline(mid) + dy + below < clipTop) lo = mid + 1 else hi = mid
        }
        for (i in lo until count) {
            val cy = originY + l.getLineBaseline(i) + dy
            if (cy - above > clipBottom) break
            if (cy + below < clipTop) continue
            val x0 = contentLeft + l.getLineLeft(i)
            val x1 = contentLeft + l.getLineRight(i)
            if (x1 > x0 && x1 >= clipLeft - t && x0 <= clipRight + t) {
                strokeDecoration(canvas, x0, x1, cy, t, color, style, underline, clipLeft, clipRight)
            }
        }
    }

    /** The placeholder's lines as `TextView` lays them out, which it keeps to itself: at the field's
     * available content width (never `mLayout`'s `VERY_WIDE` single-line width) and single-line / `maxLines`
     * cap, so an aligned or RTL single-line placeholder lines in view and a wrapped textarea placeholder lines each row. */
    private fun hintLines(): android.text.Layout? {
        val text = layout ?: return null
        val shown = hint ?: return null
        val hintWidth = max(0, (if (width > 0) width else measuredWidth) - compoundPaddingLeft - compoundPaddingRight)
        if (!multiline) {
            val boring = if (Build.VERSION.SDK_INT >= 33) {
                android.text.BoringLayout.isBoring(shown, paint, textDirectionHeuristic, isFallbackLineSpacing, null)
            } else if (layoutDirection != View.LAYOUT_DIRECTION_RTL && textDirection != View.TEXT_DIRECTION_RTL) {
                android.text.BoringLayout.isBoring(shown, paint)
            } else {
                null
            }
            if (boring != null) {
                return android.text.BoringLayout.make(
                    shown, paint, hintWidth, text.alignment,
                    lineSpacingMultiplier, lineSpacingExtra, boring, includeFontPadding,
                )
            }
        }
        val cap = if (!multiline) 1 else if (maxLines > 0) maxLines else Int.MAX_VALUE
        val builder = StaticLayout.Builder.obtain(shown, 0, shown.length, paint, hintWidth)
            .setAlignment(text.alignment)
            .setTextDirection(textDirectionHeuristic)
            .setLineSpacing(lineSpacingExtra, lineSpacingMultiplier)
            .setIncludePad(includeFontPadding)
            .setBreakStrategy(breakStrategy)
            .setHyphenationFrequency(hyphenationFrequency)
            .setJustificationMode(justificationMode)
            .setMaxLines(cap)
        if (cap == 1) builder.setEllipsize(ellipsize ?: android.text.TextUtils.TruncateAt.END)
        if (Build.VERSION.SDK_INT >= 33) builder.setUseLineSpacingFromFallbacks(isFallbackLineSpacing)
        return builder.build()
    }

    private fun strokeDecoration(
        canvas: Canvas, x0: Float, x1: Float, cy: Float, t: Float, color: Int, style: Int, underline: Boolean,
        clipLeft: Float, clipRight: Float,
    ) {
        val p = decorationPaint
        p.color = color
        p.strokeWidth = t
        p.pathEffect = null
        p.strokeCap = Paint.Cap.BUTT
        when (style) {
            1 -> {
                p.style = Paint.Style.STROKE
                val step = t + max(1f, t)
                if (underline) {
                    canvas.drawLine(x0, cy, x1, cy, p)
                    canvas.drawLine(x0, cy + step, x1, cy + step, p)
                } else {
                    canvas.drawLine(x0, cy - step * 0.5f, x1, cy - step * 0.5f, p)
                    canvas.drawLine(x0, cy + step * 0.5f, x1, cy + step * 0.5f, p)
                }
            }
            2 -> {
                p.style = Paint.Style.FILL
                val width = x1 - x0
                val r = t * 0.5f
                if (width <= t) {
                    val dr = min(width * 0.5f, r)
                    val cx = (x0 + x1) * 0.5f
                    if (dr > 0f && cx + dr >= clipLeft && cx - dr <= clipRight) {
                        canvas.drawCircle(cx, cy, dr, p)
                    }
                } else {
                    val pitch = max(2f, 2f * t)
                    var cx = x0 + r
                    if (clipLeft - r > cx) cx += ceil((clipLeft - r - cx) / pitch) * pitch
                    val limit = min(x1, clipRight + r)
                    while (cx - r < limit) {
                        if (cx + r <= x1 + 0.5f) canvas.drawCircle(cx, cy, r, p)
                        cx += pitch
                    }
                }
            }
            3 -> {
                p.style = Paint.Style.STROKE
                p.pathEffect = DashPathEffect(floatArrayOf(max(2f, 3f * t), max(1f, 2f * t)), 0f)
                canvas.drawLine(x0, cy, x1, cy, p)
            }
            4 -> {
                p.style = Paint.Style.STROKE
                val amp = max(1f, t * 1.25f)
                val half = max(2.5f, 2.5f * amp)
                val period = 2f * half
                val pad = half + t
                var x = if (clipLeft - pad > x0) x0 + floor((clipLeft - pad - x0) / period) * period else x0
                val limit = min(x1, clipRight + pad)
                if (x >= limit) return
                wavyPath.reset()
                wavyPath.moveTo(x, cy)
                var dir = -1f
                while (x < limit) {
                    val next = min(x + half, x1)
                    wavyPath.quadTo((x + next) * 0.5f, cy + dir * amp * 2f, next, cy)
                    x = next
                    dir = -dir
                }
                canvas.drawPath(wavyPath, p)
            }
            else -> {
                p.style = Paint.Style.STROKE
                canvas.drawLine(x0, cy, x1, cy, p)
            }
        }
    }
    override fun performAccessibilityAction(action: Int, arguments: android.os.Bundle?): Boolean {
        if (stand?.node?.performCustom(action) == true) return true
        if (keyListener == null && action == android.view.accessibility.AccessibilityNodeInfo.ACTION_SET_TEXT) return false
        if (AgentClipboard.active && action == android.view.accessibility.AccessibilityNodeInfo.ACTION_PASTE) {
            return onTextContextMenuItem(android.R.id.paste)
        }
        return super.performAccessibilityAction(action, arguments)
    }

    override fun onInitializeAccessibilityNodeInfo(info: android.view.accessibility.AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        if (keyListener == null) {
            info.isEditable = false
            info.removeAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
        } else if (AgentClipboard.active && (AgentClipboard.clip != null || AgentClipboard.text != null)) {
            info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_PASTE)
        }
        stand?.place(info)
    }

    override fun getAutofillType(): Int =
        if (keyListener == null) AUTOFILL_TYPE_NONE else super.getAutofillType()

    override fun autofill(value: android.view.autofill.AutofillValue?) {
        if (keyListener == null) return
        super.autofill(value)
    }

    private fun isPasswordField(): Boolean {
        if (transformationMethod is android.text.method.PasswordTransformationMethod) return true
        val cls = inputType and InputType.TYPE_MASK_CLASS
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        return (cls == InputType.TYPE_CLASS_TEXT &&
            (variation == InputType.TYPE_TEXT_VARIATION_PASSWORD || variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD)) ||
            (cls == InputType.TYPE_CLASS_NUMBER && variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD)
    }

    private fun copyCutRange(): IntRange? {
        val current = text ?: return null
        if (current.isEmpty() || isPasswordField()) return null
        val start: Int
        val end: Int
        if (isFocused) {
            val s = selectionStart
            val e = selectionEnd
            start = max(0, min(s, e))
            end = max(0, max(s, e))
        } else {
            start = 0
            end = current.length
        }
        return if (start < end) start until end else null
    }

    override fun onKeyShortcut(keyCode: Int, event: KeyEvent): Boolean {
        if (AgentClipboard.active && event.hasModifiers(KeyEvent.META_CTRL_ON)) {
            when (keyCode) {
                KeyEvent.KEYCODE_V -> return onTextContextMenuItem(android.R.id.paste)
                KeyEvent.KEYCODE_C -> return onTextContextMenuItem(android.R.id.copy)
                KeyEvent.KEYCODE_X -> return onTextContextMenuItem(android.R.id.cut)
            }
        }
        if (AgentClipboard.active && event.hasModifiers(KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON) &&
            keyCode == KeyEvent.KEYCODE_V) {
            return onTextContextMenuItem(android.R.id.pasteAsPlainText)
        }
        return super.onKeyShortcut(keyCode, event)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (AgentClipboard.active) {
            when {
                keyCode == KeyEvent.KEYCODE_PASTE ||
                    (keyCode == KeyEvent.KEYCODE_INSERT && event.hasModifiers(KeyEvent.META_SHIFT_ON)) ->
                    return onTextContextMenuItem(android.R.id.paste)
                keyCode == KeyEvent.KEYCODE_COPY -> return onTextContextMenuItem(android.R.id.copy)
                keyCode == KeyEvent.KEYCODE_CUT -> return onTextContextMenuItem(android.R.id.cut)
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onTextContextMenuItem(id: Int): Boolean {
        if (keyListener == null && (id == android.R.id.cut || id == android.R.id.paste ||
                id == android.R.id.pasteAsPlainText || id == android.R.id.replaceText ||
                id == android.R.id.undo || id == android.R.id.redo)) return false
        if (AgentClipboard.active) {
            when (id) {
                android.R.id.copy, android.R.id.cut -> {
                    val range = copyCutRange() ?: return false
                    val current = text ?: return false
                    val slice = current.subSequence(range.first, range.last + 1)
                    if (AgentClipboard.copyField(slice) == 0L) return false
                    if (id == android.R.id.cut) {
                        editableText?.delete(range.first, range.last + 1)
                    }
                    return true
                }
                android.R.id.paste, android.R.id.pasteAsPlainText -> {
                    val clip = AgentClipboard.clip
                    val pasted: CharSequence = when {
                        clip != null && clip.itemCount > 0 -> {
                            val item = clip.getItemAt(0)
                            if (id == android.R.id.pasteAsPlainText) item.coerceToText(context).toString()
                            else item.coerceToStyledText(context)
                        }
                        AgentClipboard.text != null -> AgentClipboard.text!!
                        else -> return false
                    }
                    val editable = editableText ?: return false
                    val s = selectionStart
                    val e = selectionEnd
                    val start = if (s >= 0 && e >= 0) min(s, e) else editable.length
                    val end = if (s >= 0 && e >= 0) max(s, e) else editable.length
                    editable.replace(start, end, pasted)
                    setSelection(min(start + pasted.length, editable.length))
                    return true
                }
            }
        } else if (id == android.R.id.copy || id == android.R.id.cut) {
            val range = copyCutRange() ?: return false
            val slice = text?.subSequence(range.first, range.last + 1)
            if (slice != null && !AgentClipboard.fitsBinderText(slice)) return false
            val ok = super.onTextContextMenuItem(id)
            if (ok) {
                val ticket = AgentClipboard.beginWrite()
                AgentClipboard.noteLanded(ticket)
            }
            return ok
        }
        return super.onTextContextMenuItem(id)
    }

    /** Bold Text's step is in the weight the field is given ([unadjusted]): a change of the device's font weight
     * adjustment reaches the kernel, never the field's own typeface. */
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(if (android.os.Build.VERSION.SDK_INT >= 31) Configuration(newConfig).apply { fontWeightAdjustment = 0 } else newConfig)
    }

    override fun onSelectionChanged(selStart: Int, selEnd: Int) {
        super.onSelectionChanged(selStart, selEnd)
        selected?.invoke(selStart, selEnd)
    }

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        val own = super.onCreateInputConnection(info) ?: return null
        // The framework gives every multi-line field a new-line key; a textarea with an action (its `enterkeyhint`)
        // shows that action instead, as a Compose text field with an `ImeAction` does.
        if ((info.imeOptions and EditorInfo.IME_MASK_ACTION) > EditorInfo.IME_ACTION_NONE)
            info.imeOptions = info.imeOptions and EditorInfo.IME_FLAG_NO_ENTER_ACTION.inv()
        imeInputType?.let { info.inputType = it }
        val say = { what: String -> heard?.invoke(what) }
        val done = { did: Boolean -> asked?.invoke(); did }
        val edit = { marks: Boolean -> editing?.invoke(marks) }
        // The wrapper hands each overload to the same overload of `own`: API 33's `TextAttribute` ones and API 34's
        // `replaceText` would reach the field without these.
        return object : InputConnectionWrapper(own, false) {
            override fun setComposingText(text: CharSequence?, at: Int): Boolean { say("setComposingText \"$text\""); edit(true); return done(super.setComposingText(text, at)) }
            @android.annotation.TargetApi(33)
            override fun setComposingText(text: CharSequence, at: Int, attribute: TextAttribute?): Boolean { say("setComposingText \"$text\""); edit(true); return done(super.setComposingText(text, at, attribute)) }
            override fun setComposingRegion(start: Int, end: Int): Boolean { say("setComposingRegion $start..$end"); edit(true); return done(super.setComposingRegion(start, end)) }
            @android.annotation.TargetApi(33)
            override fun setComposingRegion(start: Int, end: Int, attribute: TextAttribute?): Boolean { say("setComposingRegion $start..$end"); edit(true); return done(super.setComposingRegion(start, end, attribute)) }
            override fun commitText(text: CharSequence?, at: Int): Boolean { say("commitText \"$text\""); edit(false); return done(super.commitText(text, at)) }
            @android.annotation.TargetApi(33)
            override fun commitText(text: CharSequence, at: Int, attribute: TextAttribute?): Boolean { say("commitText \"$text\""); edit(false); return done(super.commitText(text, at, attribute)) }
            @android.annotation.TargetApi(34)
            override fun replaceText(start: Int, end: Int, text: CharSequence, at: Int, attribute: TextAttribute?): Boolean {
                say("replaceText $start..$end \"$text\""); edit(false); return done(super.replaceText(start, end, text, at, attribute))
            }
            override fun finishComposingText(): Boolean { say("finishComposingText"); edit(false); return done(super.finishComposingText()) }
            override fun deleteSurroundingText(before: Int, after: Int): Boolean { say("deleteSurroundingText $before, $after"); edit(false); return done(super.deleteSurroundingText(before, after)) }
            override fun deleteSurroundingTextInCodePoints(before: Int, after: Int): Boolean { say("deleteSurroundingTextInCodePoints $before, $after"); edit(false); return done(super.deleteSurroundingTextInCodePoints(before, after)) }
        }
    }
}

