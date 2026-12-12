package dev.exact.canvas

import android.app.Activity
import android.content.ClipData
import android.text.InputType
import android.view.ContentInfo
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.TextAttribute
import android.widget.EditText
import android.widget.FrameLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowLooper
import java.io.File
import java.lang.ref.WeakReference
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FieldsTest {
    companion object {
        private val family = File("../../painted/tests/fonts/Inter-Regular.ttf").canonicalPath + "#0"

        /** A statement of one field, id 1, with these font features; with a size, placed in that box. */
        fun statement(features: String = "", x: Float = 0f, y: Float = 0f, w: Float = 0f, h: Float = 0f, flags: Int = 0, align: Int = 0, revision: Int = 0, caret: Int = 0, keyboard: Int = 0, limit: Int = -1): IntArray =
            statement(listOf(Told(1, x, y, w, h, if (w > 0f) 1 else 0, flags, "1111", features, align, revision, caret, keyboard = keyboard, limit = limit)))

        /** One field of a statement: its id, box, state (1 placed, 2 inert, 4 its node takes drops, 8 one above it
         * does), look flags, value, font features, alignment, selection revision and caret, its clip
         * (x, y, width, height; none when null), and its placeholder and its colour. */
        data class Told(val id: Int, val x: Float, val y: Float, val w: Float, val h: Float, val state: Int, val flags: Int = 0,
            val value: String = "$id", val features: String = "", val align: Int = 0, val revision: Int = 0, val caret: Int = 0,
            val clip: FloatArray? = null, val edit: Int = 0, val keyboard: Int = 0, val limit: Int = -1,
            val decorationColor: Int = 0, val decorationThickness: Float = 0f, val placeholder: String = "",
            val hint: Int = 0, val strikeColor: Int = 0, val strikeThickness: Float = 0f, val underlineOffset: Float = 0f)

        fun statement(told: List<Told>): IntArray {
            val words = mutableListOf(told.size)
            fun string(s: String) {
                val bytes = s.toByteArray(Charsets.UTF_8)
                words.add(bytes.size)
                for (part in bytes.toList().chunked(4)) {
                    words.add(part.foldIndexed(0) { i, word, b -> word or ((b.toInt() and 255) shl (i * 8)) })
                }
            }
            for (t in told) {
                val clip = t.clip ?: floatArrayOf(0f, 0f, -1f, -1f)
                words.addAll(listOf(t.id, 0, t.state, 0, t.x.toBits(), t.y.toBits(), t.w.toBits(), t.h.toBits()) + clip.map(Float::toBits) + t.edit)
                string(t.value)
                words.addAll(listOf(t.flags, t.keyboard, 0, 0, t.limit, t.align, -16777216, t.hint, 0, 0, 0, 40f.toBits(), 400, 0, 0, t.revision, t.caret, t.caret, t.decorationColor, t.decorationThickness.toBits(), t.strikeColor, t.strikeThickness.toBits(), t.underlineOffset.toBits()))
                for (s in listOf(t.placeholder, "", family, "", t.features)) string(s)
            }
            return words.toIntArray()
        }
    }

    @Test fun anOlderStatementCannotMoveTheCaretInANewerEdit() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement())
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        text.append("x")
        text.setSelection(5)
        fields.told(statement(revision = 1, caret = 2))
        assertEquals("1111x", text.text.toString())
        assertEquals(5, text.selectionStart)
        assertEquals(5, text.selectionEnd)
    }

    @Test fun aFilteredValueCarriesTheEndpointsOfTheNativeSelection() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        var edit = 0
        fun show(value: String) {
            fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, value = value, edit = edit))))
        }
        show("")
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        fun check(typed: String, start: Int, end: Int, accepted: String, afterStart: Int, afterEnd: Int) {
            text.text.replace(0, text.length(), typed)
            edit++
            text.setSelection(start, end)
            show(accepted)
            assertEquals(accepted, text.text.toString())
            assertEquals(afterStart, text.selectionStart)
            assertEquals(afterEnd, text.selectionEnd)
        }
        check("40a", 3, 3, "40", 2, 2)
        check("4a0", 2, 2, "40", 1, 1)
        check("a0", 1, 1, "0", 0, 0)
        check("47x0", 3, 3, "470", 2, 2)
        check("hello", 4, 1, "HELLO", 4, 1)
    }

    @Config(shadows = [ScrollTouchTest.Host::class])
    @Test fun decimalAndNumericTextFieldsPreserveEditsAndRequestKeypad() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement(flags = 1024, keyboard = 5, limit = 10))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertFalse(text.keyListener is android.text.method.DigitsKeyListener)
        val info = EditorInfo()
        val ime = requireNotNull(text.onCreateInputConnection(info))
        val decimal = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL or InputType.TYPE_NUMBER_FLAG_SIGNED
        assertEquals(decimal, info.inputType)
        for (paste in listOf("0,0475", "1,000", "1.234,56", "1\u202f234,56", "0.0475", "123456789012")) {
            text.setText("seed")
            text.selectAll()
            assertTrue(ime.commitText(paste, 1))
            assertEquals(paste.take(10), text.text.toString())
            text.setText("seed")
            text.selectAll()
            val clip = ContentInfo.Builder(ClipData.newPlainText("amount", paste), ContentInfo.SOURCE_CLIPBOARD).build()
            assertNull(text.performReceiveContent(clip))
            assertEquals(paste.take(10), text.text.toString())
        }

        // Numeric and tel inputmodes on text fields request their keypads without stripping pasted punctuation.
        fields.told(statement(flags = 1024, keyboard = 4))
        assertFalse(text.keyListener is android.text.method.DigitsKeyListener)
        val numericInfo = EditorInfo()
        val numericIme = requireNotNull(text.onCreateInputConnection(numericInfo))
        assertEquals(InputType.TYPE_CLASS_NUMBER, numericInfo.inputType)
        text.selectAll()
        assertTrue(numericIme.commitText("123-456", 1))
        assertEquals("123-456", text.text.toString())

        fields.told(statement(flags = 1024, keyboard = 3))
        assertFalse(text.keyListener is android.text.method.DialerKeyListener)
        val telInfo = EditorInfo()
        val telIme = requireNotNull(text.onCreateInputConnection(telInfo))
        assertEquals(InputType.TYPE_CLASS_PHONE, telInfo.inputType)
        text.selectAll()
        assertTrue(telIme.commitText("+1 (555) 234-5678 ext. 9", 1))
        assertEquals("+1 (555) 234-5678 ext. 9", text.text.toString())

        // A multiline textarea with inputmode="decimal" keeps TYPE_TEXT_FLAG_MULTI_LINE while hinting the decimal keypad.
        fields.told(statement(flags = 1024 or 1, keyboard = 5))
        assertTrue(text.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE != 0)
        assertFalse(text.keyListener is android.text.method.DigitsKeyListener)
        val areaInfo = EditorInfo()
        assertNotNull(text.onCreateInputConnection(areaInfo))
        assertEquals(decimal, areaInfo.inputType)

        // Switching inputmode on a focused text field restarts input with the updated EditorInfo.inputType.
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val focusedFields = Fields(activity)
        activity.setContentView(focusedFields)
        focusedFields.told(statement(flags = 1024, keyboard = 5))
        val focused = (focusedFields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertTrue(focused.requestFocus())
        focusedFields.told(statement(flags = 1024, keyboard = 4))
        val switchedInfo = EditorInfo()
        assertNotNull(focused.onCreateInputConnection(switchedInfo))
        assertEquals(InputType.TYPE_CLASS_NUMBER, switchedInfo.inputType)

        // Toggling read-only off restores a text KeyListener (not DigitsKeyListener) and keeps the decimal keypad hint.
        fields.told(statement(flags = 1024 or 8, keyboard = 5))
        assertNull(text.keyListener)
        fields.told(statement(flags = 1024, keyboard = 5))
        assertNotNull(text.keyListener)
        assertFalse(text.keyListener is android.text.method.DigitsKeyListener)
        val restoredInfo = EditorInfo()
        assertNotNull(text.onCreateInputConnection(restoredInfo))
        assertEquals(decimal, restoredInfo.inputType)

        // Reusing the same editor for a real number field restores Android's DigitsKeyListener and clears the override.
        fields.told(statement(keyboard = 5))
        assertTrue(text.keyListener is android.text.method.DigitsKeyListener)
        fields.told(statement(keyboard = 0))
        val plainInfo = EditorInfo()
        assertNotNull(text.onCreateInputConnection(plainInfo))
        assertEquals(InputType.TYPE_CLASS_TEXT, plainInfo.inputType and InputType.TYPE_MASK_CLASS)
    }

    @Test fun fieldsApplyDirectionWithoutReversingPhysicalAlignment() {
        val context = RuntimeEnvironment.getApplication()
        context.applicationInfo.flags = context.applicationInfo.flags or android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL
        val fields = Fields(context)
        fields.layoutDirection = android.view.View.LAYOUT_DIRECTION_RTL
        for (rtl in listOf(true, false, true)) {
            for (align in listOf(0, 2)) {
                fields.told(statement(x = 24f, y = 16f, w = 100f, h = 48f, flags = if (rtl) 512 else 0, align = align))
                fields.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, android.view.View.MeasureSpec.EXACTLY),
                    android.view.View.MeasureSpec.makeMeasureSpec(200, android.view.View.MeasureSpec.EXACTLY))
                fields.layout(0, 0, 400, 200)
                val port = fields.getChildAt(0) as FrameLayout
                val text = port.getChildAt(0) as EditText
                // Where it stands among the fields: its port is its box (`Fields.position`)
                assertEquals(listOf(24f, 16f, 24f, 16f), listOf(port.x + text.x, port.y + text.y, port.x, port.y))
                assertEquals(if (rtl) android.view.View.LAYOUT_DIRECTION_RTL else android.view.View.LAYOUT_DIRECTION_LTR, text.layoutDirection)
                assertEquals(if (rtl) android.view.View.TEXT_DIRECTION_RTL else android.view.View.TEXT_DIRECTION_LTR, text.textDirection)
                assertEquals(if (align == 2) android.view.Gravity.RIGHT else android.view.Gravity.LEFT,
                    android.view.Gravity.getAbsoluteGravity(text.gravity, text.layoutDirection) and android.view.Gravity.HORIZONTAL_GRAVITY_MASK)
            }
        }
    }

    @Test fun displayedFieldsApplyAndClearNumericFeatures() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement("'tnum' 1"))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertEquals("'tnum' 1", text.fontFeatureSettings)
        assertEquals(text.paint.measureText("1111"), text.paint.measureText("8888"), 0.01f)
        fields.told(statement("'tnum' 0"))
        assertEquals("'tnum' 0", text.fontFeatureSettings)
        val normal = text.paint.measureText("1111")
        assertTrue(normal < text.paint.measureText("8888"))
        fields.told(statement("'tnum' 1"))
        fields.told(statement(""))
        assertNull(text.fontFeatureSettings)
        assertEquals(normal, text.paint.measureText("1111"), 0.01f)
    }

    @Test fun measurementAppliesAndClearsTheDisplayedFieldsFeatures() {
        val before = Fields.context
        Fields.context = RuntimeEnvironment.getApplication()
        try {
            for (flags in listOf(0, 2)) {
                fun width(text: String, features: String): Long =
                    Fields.measure(40f, 400, flags, 0f, 0f, family, "", features, text, -1f) and 0x1fffff
                val normal = width("1111", "")
                assertTrue(normal < width("8888", ""))
                val tabular = width("1111", "'tnum' 1")
                assertEquals(tabular, width("8888", "'tnum' 1"))
                assertTrue(normal < tabular)
                assertEquals(normal, width("1111", "'tnum' 0"))
                assertEquals(tabular, width("1111", "'tnum' 1"))
                assertEquals(normal, width("1111", ""))
            }
        } finally {
            Fields.context = before
        }
    }

    /** The measurer lives as long as exact2's thread, which outlives every activity (LLP 1115.001 D15.1): an activity
     * it measured for, once destroyed, is collected. */
    @Test fun theMeasurerKeepsNoActivity() {
        val before = Fields.context
        var opened: org.robolectric.android.controller.ActivityController<Activity>? =
            Robolectric.buildActivity(Activity::class.java).setup()
        val activity = WeakReference(opened!!.get())
        Fields.context = activity.get()
        val (measured, done) = CountDownLatch(1) to CountDownLatch(1)
        val thread = Thread {
            Fields.measure(16f, 400, 0, 0f, 0f, family, "", "", "x", -1f)
            measured.countDown()
            done.await()
        }
        try {
            thread.start()
            assertTrue(measured.await(10, TimeUnit.SECONDS))
            Fields.context = null
            opened.pause().stop().destroy()
            opened = null
            for (k in 0 until 20) {
                if (activity.get() == null) break
                System.gc()
                Thread.sleep(50)
            }
            assertNull("the destroyed activity is unreachable", activity.get())
        } finally {
            done.countDown()
            thread.join()
            Fields.context = before
        }
    }

    /** A selection made backward, which Android gives anchor first, is the same range. */
    @Test fun aBackwardSelectionIsReadStartFirst() {
        assertEquals(2 to 3, ordered(3, 2))
        assertEquals(2 to 3, ordered(2, 3))
        assertEquals(0 to 0, ordered(-1, -1))
    }

    @Test fun readOnlyFieldIsSelectableAndTogglesBackToEditableCleanly() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        // Initial read-only field (flags = READONLY = 8).
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "Solo lectura"))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertNull(text.keyListener)
        assertTrue(text.isTextSelectable)
        assertFalse(text.showSoftInputOnFocus)
        assertTrue(text.isFocusable)
        assertTrue(text.isFocusableInTouchMode)
        assertTrue(text.isLongClickable)

        // Unrelated style changes while still read-only must keep the active selection intact.
        text.setSelection(0, 4)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "Solo lectura", align = 1))))
        assertNull(text.keyListener)
        assertTrue(text.isTextSelectable)
        assertEquals(0, text.selectionStart)
        assertEquals(4, text.selectionEnd)

        // Programmatic value updates still apply while read-only.
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "Nuevo valor", align = 1))))
        assertEquals("Nuevo valor", text.text.toString())

        // Leaving read-only restores editable input, movement, touch focus, click and long-click.
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 0, value = "Nuevo valor", align = 1))))
        assertFalse(text.isTextSelectable)
        assertNotNull(text.keyListener)
        assertTrue(text.showSoftInputOnFocus)
        assertTrue(text.movementMethod is android.text.method.ArrowKeyMovementMethod)
        assertTrue(text.isFocusable)
        assertTrue(text.isFocusableInTouchMode)
        assertTrue(text.isClickable)
        assertTrue(text.isLongClickable)
        text.text.append(" ok")
        assertEquals("Nuevo valor ok", text.text.toString())
    }

    @Test fun inertReadOnlyFieldStaysNonFocusable() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        // state = PLACED (1) | INERT (2) = 3, flags = READONLY (8).
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 3, flags = 8, value = "covered"))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertTrue(text.isTextSelectable)
        assertFalse(text.isFocusable)
        assertFalse(text.isFocusableInTouchMode)
        // Becoming interactive restores focusability.
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "covered"))))
        assertTrue(text.isFocusable)
        assertTrue(text.isFocusableInTouchMode)
    }

    @Config(shadows = [ScrollTouchTest.Host::class])
    @Test fun keyboardZeroForHostedReadOnlyFieldPreservesFocusAndSelection() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        activity.intent.putExtra("warm", "0")
        val view = ExactView(activity, false) {}
        val fields = Fields(activity).also { it.view = view }
        val root = FrameLayout(activity)
        root.addView(view, FrameLayout.LayoutParams(400, 400))
        root.addView(fields, FrameLayout.LayoutParams(400, 400))
        activity.setContentView(root)
        view.fields = fields
        view.keys = Keys(view)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "Solo lectura"))))
        val text = fields.text(1)!!

        // Simulate a long-press on an unfocused read-only field: Android focuses the field and selects a word,
        // then exact2 responds with Request::Keyboard(state = 0, field = 1). That response must hide any
        // keyboard without blurring the read-only field or clearing its selection.
        val imm = activity.getSystemService(android.view.inputmethod.InputMethodManager::class.java)
        val shadowImm = org.robolectric.Shadows.shadowOf(imm)
        assertTrue(text.requestFocus())
        imm.showSoftInput(text, 0)
        assertTrue(shadowImm.isSoftInputVisible)
        text.setSelection(0, 4)
        view.keyboard(0, 1)
        assertTrue("read-only field kept focus after keyboard(0, 1)", text.isFocused)
        assertFalse("keyboard(0, 1) hid open IME", shadowImm.isSoftInputVisible)
        assertEquals(0, text.selectionStart)
        assertEquals(4, text.selectionEnd)

        // Copy succeeds while cut and paste are refused and do not mutate a read-only field or bump edits.
        val clipboard = activity.getSystemService(android.content.ClipboardManager::class.java)
        assertTrue(text.onTextContextMenuItem(android.R.id.copy))
        assertEquals("Solo", clipboard.primaryClip?.getItemAt(0)?.text?.toString())
        clipboard.setPrimaryClip(android.content.ClipData.newPlainText("test", "OTHER"))
        assertFalse(text.onTextContextMenuItem(android.R.id.cut))
        assertFalse(text.onTextContextMenuItem(android.R.id.paste))
        assertFalse(text.onTextContextMenuItem(android.R.id.pasteAsPlainText))
        assertEquals("Solo lectura", text.text.toString())
        assertEquals("OTHER", clipboard.primaryClip?.getItemAt(0)?.text?.toString())

        // Blurring (state = 0, field = 0) moves focus off the hosted field.
        view.keyboard(0, 0)
        assertFalse("read-only field blurred after keyboard(0, 0)", text.isFocused)

        // Programmatic focus of an unfocused read-only field (state = 0, field = 1) focuses it without keyboard.
        imm.showSoftInput(view, 0)
        assertTrue(shadowImm.isSoftInputVisible)
        view.keyboard(0, 1)
        assertTrue("read-only field focused by keyboard(0, 1)", text.isFocused)
        assertFalse("programmatic focus of read-only field keeps IME hidden", shadowImm.isSoftInputVisible)

        // Focused read-only field toggling back to editable preserves focus and selection.
        text.setSelection(1, 5)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 0, value = "Solo lectura"))))
        assertTrue("focus survives readonly -> editable transition", text.isFocused)
        assertEquals(1, text.selectionStart)
        assertEquals(5, text.selectionEnd)

        // Already-selectable read-only field changing between password and plain with unchanged text keeps focus and selection.
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 10, value = "secret"))))
        assertTrue(text.transformationMethod is android.text.method.PasswordTransformationMethod)
        assertTrue(text.requestFocus())
        text.setSelection(1, 5)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "secret"))))
        assertFalse(text.transformationMethod is android.text.method.PasswordTransformationMethod)
        assertTrue("focus survives read-only password -> plain", text.isFocused)
        assertEquals(1, text.selectionStart)
        assertEquals(5, text.selectionEnd)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 10, value = "secret"))))
        assertTrue(text.transformationMethod is android.text.method.PasswordTransformationMethod)
        assertTrue("focus survives read-only plain -> password", text.isFocused)
        assertEquals(1, text.selectionStart)
        assertEquals(5, text.selectionEnd)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "plain"))))
        assertFalse(text.transformationMethod is android.text.method.PasswordTransformationMethod)

        // Read-only field blocks accessibility ACTION_SET_TEXT and autofill mutation.
        val info = android.view.accessibility.AccessibilityNodeInfo.obtain()
        try {
            text.onInitializeAccessibilityNodeInfo(info)
            assertFalse("read-only field reports non-editable in accessibility", info.isEditable)
            assertFalse("read-only field omits ACTION_SET_TEXT", info.actionList.contains(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT))
        } finally {
            info.recycle()
        }
        val args = android.os.Bundle().apply { putCharSequence(android.view.accessibility.AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "tampered") }
        assertFalse(text.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_SET_TEXT, args))
        assertEquals(android.view.View.AUTOFILL_TYPE_NONE, text.autofillType)
        text.autofill(android.view.autofill.AutofillValue.forText("tampered"))
        assertEquals("plain", text.text.toString())

        // inputmode="none" (keyboard = 7) hides the IME even when focus is requested with keyboard = true.
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 0, value = "plain", keyboard = 7))))
        imm.showSoftInput(text, 0)
        assertTrue(shadowImm.isSoftInputVisible)
        fields.focus(1, keyboard = true)
        assertTrue(text.isFocused)
        assertFalse("inputmode=none hides IME on focus", shadowImm.isSoftInputVisible)

        // Unfocusable inert field still hides an open IME on keyboard = false and retries focus once interactive.
        fields.blur(false)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 3, flags = 8, value = "plain"))))
        imm.showSoftInput(view, 0)
        assertTrue(shadowImm.isSoftInputVisible)
        fields.focus(1, keyboard = false)
        assertFalse("inert field could not take focus yet", text.isFocused)
        assertFalse("failed requestFocus with keyboard=false still hid IME", shadowImm.isSoftInputVisible)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = "plain"))))
        assertTrue("pending focus succeeded once field became interactive", text.isFocused)

        // When a WebView owns focus, keyboard(0, 1) keeps the WebView guard and does not focus the hosted field.
        val web = object : android.webkit.WebView(activity) { override fun findFocus(): android.view.View = this }
        val inner = android.view.View(activity).apply { isFocusable = true; isFocusableInTouchMode = true }
        web.addView(inner, FrameLayout.LayoutParams(200, 200))
        root.addView(web, FrameLayout.LayoutParams(200, 200))
        assertTrue(inner.requestFocus())
        assertTrue(view.rootView.findFocus() is android.webkit.WebView)
        view.keyboard(0, 1)
        assertFalse("WebView guard prevented hosted focus steal on keyboard(0, 1)", text.isFocused)
    }

    @Test fun clippingAFieldPortOnScrollDoesNotRequestLayout() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val fields = Fields(activity)
        val root = FrameLayout(activity).apply { addView(fields, FrameLayout.LayoutParams(400, 800)) }
        activity.setContentView(root)
        fields.told(statement(listOf(Told(1, 20f, 100f, 200f, 48f, 1, clip = floatArrayOf(0f, 80f, 400f, 600f)))))
        root.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, android.view.View.MeasureSpec.EXACTLY),
            android.view.View.MeasureSpec.makeMeasureSpec(800, android.view.View.MeasureSpec.EXACTLY))
        root.layout(0, 0, 400, 800)
        val port = fields.getChildAt(0) as FrameLayout
        assertFalse("clean baseline before scroll clipping", fields.isLayoutRequested)
        assertEquals(200, port.width)
        assertEquals(48, port.height)

        // Scroll the field partially across the top clip edge: port shrinks without requesting a ViewRootImpl layout.
        fields.told(statement(listOf(Told(1, 20f, 60f, 200f, 48f, 1, clip = floatArrayOf(0f, 80f, 400f, 600f)))))
        assertFalse("port resize during scroll clip must not request layout", fields.isLayoutRequested)
        assertFalse("root must not request layout", root.isLayoutRequested)
        assertEquals(200, port.width)
        assertEquals(28, port.height)
        assertEquals(80f, port.translationY, 0f)
        assertEquals(-20f, port.getChildAt(0).translationY, 0f)
    }

    @Config(shadows = [ComposingHost::class])
    @Test fun aFocusedFieldCoveredWholeKeepsItsFocus() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val fields = Fields(activity)
        val root = FrameLayout(activity).apply { addView(fields, FrameLayout.LayoutParams(400, 800)) }
        activity.setContentView(root)
        root.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, android.view.View.MeasureSpec.EXACTLY),
            android.view.View.MeasureSpec.makeMeasureSpec(800, android.view.View.MeasureSpec.EXACTLY))
        root.layout(0, 0, 400, 800)
        fields.told(statement(listOf(Told(1, 20f, 100f, 200f, 48f, 1, flags = 0, value = "hello"))))
        val port = fields.getChildAt(0) as FrameLayout
        val text = port.getChildAt(0) as EditText
        assertTrue(text.requestFocus())
        assertTrue(text.isFocused)

        // The clip no longer reaches the field, as when the keyboard lifts a bar over it: the port is not left empty,
        // because the platform takes the focus from a view of no size.
        fields.told(statement(listOf(Told(1, 20f, 100f, 200f, 48f, 1, flags = 0, value = "hello", clip = floatArrayOf(0f, 500f, 400f, 100f)))))
        ShadowLooper.idleMainLooper()
        assertEquals("covered whole, a focused field's port keeps a pixel", 1, port.width)
        assertEquals(1, port.height)
        assertTrue("and keeps the focus", text.isFocused)

        assertTrue("no retained pixel can receive a drag", port.x + port.width <= 0f && port.y + port.height <= 0f)
        val down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 21f, 101f, 0)
        try { assertFalse("the covered field does not take a tap", fields.touch(down)) } finally { down.recycle() }
        assertEquals(20f, port.x + text.x, 0f)
        assertEquals(100f, port.y + text.y, 0f)
        fields.told(statement(listOf(Told(1, 20f, 100f, 200f, 48f, 1, value = "hello"))))
        assertEquals(200, port.width)
        assertEquals(48, port.height)
        assertEquals(20f, port.x, 0f)
        assertEquals(100f, port.y, 0f)
        assertTrue(text.isFocused)

        // Once the focus goes, the port is empty again, as for any field covered whole.
        fields.told(statement(listOf(Told(1, 20f, 100f, 200f, 48f, 1, value = "hello", clip = floatArrayOf(0f, 500f, 400f, 100f)))))
        text.clearFocus()
        ShadowLooper.idleMainLooper()
        assertFalse(text.isFocused)
        assertEquals(0, port.width)
        assertEquals(0, port.height)
    }

    @Test fun focusingAnOffscreenHostedFieldDoesNotAskAncestorsToScroll() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val fields = Fields(activity)
        var ancestorScrollRequests = 0
        val outer = object : FrameLayout(activity) {
            override fun requestChildRectangleOnScreen(child: android.view.View, rectangle: android.graphics.Rect, immediate: Boolean): Boolean {
                ancestorScrollRequests++
                return true
            }
        }
        outer.isFocusableInTouchMode = true
        outer.addView(fields, FrameLayout.LayoutParams(400, 800))
        activity.setContentView(outer)
        fields.told(statement(listOf(Told(1, 0f, 3000f, 200f, 48f, 1, flags = 0, value = "hello"))))
        val port = fields.getChildAt(0) as FrameLayout
        val text = port.getChildAt(0) as EditText
        val rect = android.graphics.Rect(0, 0, 16, 16)
        val listener = checkNotNull(text.onFocusChangeListener)
        text.setOnFocusChangeListener { view, hasFocus ->
            listener.onFocusChange(view, hasFocus)
            if (hasFocus) text.requestRectangleOnScreen(rect)
        }
        fields.focus(1, keyboard = true)
        assertTrue(text.isFocused)
        assertEquals(1, ancestorScrollRequests)
        val exact = android.view.View.MeasureSpec.EXACTLY
        outer.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, exact),
            android.view.View.MeasureSpec.makeMeasureSpec(800, exact))
        outer.layout(0, 0, 400, 800)
        text.viewTreeObserver.dispatchOnPreDraw()
        assertNotNull(text.layout)
        val before = ancestorScrollRequests
        fields.blur()
        assertFalse(text.isFocused)
        fields.focus(1, keyboard = true, preventScroll = true)
        assertTrue(text.isFocused)
        assertEquals(before, ancestorScrollRequests)
        text.viewTreeObserver.dispatchOnPreDraw()
        assertEquals(before, ancestorScrollRequests)
        text.requestRectangleOnScreen(rect)
        assertEquals(before + 1, ancestorScrollRequests)
    }

    @Test fun textareaMeasuredAndPlacedAtOneSnappedPhysicalWidthKeepsLineCount() {
        val before = Fields.context
        Fields.context = RuntimeEnvironment.getApplication()
        try {
            val sample = "1234 5678 9012"
            val sizePx = 21f
            fun heightAt(w: Float): Int = ((Fields.measure(sizePx, 400, 2, 0f, 0f, "", "", "", sample, w) ushr 21) and 0x1fffff).toInt()
            // 101 px holds two lines while 100 px wraps to a third line.
            val h101 = heightAt(101f)
            val h100 = heightAt(100f)
            assertTrue("expected 100 px ($h100) to wrap taller than 101 px ($h101)", h100 > h101)

            val fields = Fields(RuntimeEnvironment.getApplication())
            // Deliver the exact same snapped physical width (101 px) to Fields.told.
            val words = mutableListOf(1)
            fun string(s: String) {
                val bytes = s.toByteArray(Charsets.UTF_8)
                words.add(bytes.size)
                for (part in bytes.toList().chunked(4)) {
                    words.add(part.foldIndexed(0) { i, word, b -> word or ((b.toInt() and 255) shl (i * 8)) })
                }
            }
            words.addAll(listOf(1, 0, 1, 0, 17f.toBits(), 10f.toBits(), 101f.toBits(), h101.toFloat().toBits(),
                0f.toBits(), 0f.toBits(), (-1f).toBits(), (-1f).toBits(), 0))
            string(sample)
            words.addAll(IntArray(Fields.LOOK).also { it[0] = 1; it[4] = -1; it[6] = -16777216; it[11] = sizePx.toBits(); it[12] = 400 }.toList())
            repeat(5) { string("") }
            fields.told(words.toIntArray())

            val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
            assertEquals(101, text.width)
            assertEquals(h101, text.height)
            assertEquals(h101, text.layout.height)
        } finally {
            Fields.context = before
        }
    }

    @Test fun textDecorationDrawsAndClearsWhilePreservingSelectionAndComposingSpan() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, value = "Docs"))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        text.setSelection(1, 3)
        android.view.inputmethod.BaseInputConnection.setComposingSpans(text.editableText)
        fun countRedPixels(): Int {
            val bmp = android.graphics.Bitmap.createBitmap(200, 64, android.graphics.Bitmap.Config.ARGB_8888)
            val canvas = android.graphics.Canvas(bmp)
            text.draw(canvas)
            var red = 0
            for (y in 0 until 64) for (x in 0 until 200) {
                val c = bmp.getPixel(x, y)
                if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) red++
            }
            bmp.recycle()
            return red
        }
        assertEquals(0, countRedPixels())

        // Apply underline + red + 3px thickness (simulating :focus-visible text-decoration="underline red 3px").
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, flags = 2048, value = "Docs",
            decorationColor = 0xffff0000.toInt(), decorationThickness = 3f))))
        assertEquals(1, text.selectionStart)
        assertEquals(3, text.selectionEnd)
        assertTrue("composing span must survive decoration update",
            android.view.inputmethod.BaseInputConnection.getComposingSpanStart(text.editableText) >= 0)
        assertTrue("red underline pixels should be painted", countRedPixels() > 50)

        // Clear decoration (simulating focus leaving).
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, flags = 0, value = "Docs"))))
        assertEquals(1, text.selectionStart)
        assertEquals(3, text.selectionEnd)
        assertEquals("red underline pixels should clear", 0, countRedPixels())
    }

    /** An empty textarea's wrapped placeholder takes the field's lines, each underlined under its own words. */
    @Test fun aWrappedPlaceholderIsUnderlinedLineByLine() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement(listOf(Told(1, 0f, 0f, 160f, 200f, 1, flags = 1 or 2048, value = "",
            decorationColor = 0xffff0000.toInt(), decorationThickness = 3f, placeholder = "one two three four",
            hint = 0xff888888.toInt()))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        text.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY))
        text.layout(0, 0, 160, 200)
        val bmp = android.graphics.Bitmap.createBitmap(160, 200, android.graphics.Bitmap.Config.ARGB_8888)
        text.draw(android.graphics.Canvas(bmp))
        // Each band of rows with red in it, and how far right its red reaches.
        val bands = mutableListOf<IntArray>()
        for (y in 0 until 200) {
            val red = (0 until 160).filter { x ->
                val c = bmp.getPixel(x, y)
                ((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40
            }
            if (red.isEmpty()) continue
            val last = bands.lastOrNull()
            if (last != null && last[1] == y - 1) { last[1] = y; last[2] = maxOf(last[2], red.last()) }
            else bands.add(intArrayOf(y, y, red.last()))
        }
        bmp.recycle()
        assertTrue("an underline under each of the placeholder's lines: ${bands.map { it.toList() }}", bands.size >= 2)
        for (band in bands) assertTrue("each line's underline ends at its words: ${band.toList()}", band[2] < 159)
    }

    /** A `currentcolor` line (bit 16) is drawn in the ink of what the field shows: an empty field's placeholder's. */
    @Test fun aCurrentColorLineTakesThePlaceholdersInk() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fun redPixels(flags: Int): Int {
            fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, flags = flags, value = "", placeholder = "Name",
                hint = 0xffff0000.toInt(), decorationThickness = 3f))))
            val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
            text.measure(View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(64, View.MeasureSpec.EXACTLY))
            text.layout(0, 0, 200, 64)
            val bmp = android.graphics.Bitmap.createBitmap(200, 64, android.graphics.Bitmap.Config.ARGB_8888)
            text.draw(android.graphics.Canvas(bmp))
            var red = 0
            for (y in 0 until 64) for (x in 0 until 200) {
                val c = bmp.getPixel(x, y)
                if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) red++
            }
            bmp.recycle()
            return red
        }
        val glyphs = redPixels(0)
        val lined = redPixels(2048 or (1 shl 16))
        assertTrue("the placeholder's red line under its red glyphs: $lined over $glyphs", lined > glyphs + 20)
    }

    /** A centered, right-aligned, or RTL single-line input placeholder is underlined inside the field's width,
     * and capped to one line so wrapped overflow lines are not underlined. */
    @Test fun alignedSingleLineInputPlaceholdersUnderlineInsideBounds() {
        for ((label, align, flags) in listOf(
            Triple("center", 1, 2048),
            Triple("right", 2, 2048),
            Triple("rtl", 2, 512 or 2048),
        )) {
            val fields = Fields(RuntimeEnvironment.getApplication())
            fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, flags = flags, align = align, value = "",
                decorationColor = 0xffff0000.toInt(), decorationThickness = 3f, placeholder = "Hi",
                hint = 0xff888888.toInt()))))
            val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
            val bmp = android.graphics.Bitmap.createBitmap(200, 64, android.graphics.Bitmap.Config.ARGB_8888)
            text.draw(android.graphics.Canvas(bmp))
            var red = 0
            var minX = 200
            var maxX = -1
            for (y in 0 until 64) for (x in 0 until 200) {
                val c = bmp.getPixel(x, y)
                if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) {
                    red++; if (x < minX) minX = x; if (x > maxX) maxX = x
                }
            }
            bmp.recycle()
            assertTrue("$label placeholder must paint red underline inside 200px (red=$red)", red > 30)
            when (label) {
                "center" -> assertTrue("$label underline should sit near center: $minX..$maxX", minX > 40 && maxX < 160)
                "right", "rtl" -> assertTrue("$label underline should sit near right edge: $minX..$maxX", minX > 100 && maxX >= 190)
            }
        }
        // Single-line input with long placeholder: check how many lines TextView's own mHintLayout draws vs our underlines.
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement(listOf(Told(1, 0f, 0f, 120f, 200f, 1, flags = 2048, value = "",
            decorationColor = 0xffff0000.toInt(), decorationThickness = 3f,
            placeholder = "one two three four five six", hint = 0xff00aa00.toInt()))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        val bmp = android.graphics.Bitmap.createBitmap(120, 200, android.graphics.Bitmap.Config.ARGB_8888)
        text.draw(android.graphics.Canvas(bmp))
        val redBands = mutableListOf<IntRange>()
        val greenBands = mutableListOf<IntRange>()
        for (y in 0 until 200) {
            var anyRed = false; var anyGreen = false
            for (x in 0 until 120) {
                val c = bmp.getPixel(x, y)
                val r = (c ushr 16) and 0xff; val g = (c ushr 8) and 0xff; val b = c and 0xff
                if (r > 200 && g < 40 && b < 40) anyRed = true
                if (g > 120 && r < 40 && b < 40) anyGreen = true
            }
            if (anyRed) {
                val last = redBands.lastOrNull()
                if (last != null && last.last == y - 1) redBands[redBands.lastIndex] = last.first..y else redBands.add(y..y)
            }
            if (anyGreen) {
                val last = greenBands.lastOrNull()
                if (last != null && last.last == y - 1) greenBands[greenBands.lastIndex] = last.first..y else greenBands.add(y..y)
            }
        }
        bmp.recycle()
        assertEquals("underlines ($redBands) must match TextView hint glyph bands ($greenBands), maxLines=${text.maxLines}, isSingleLine=${text.isSingleLine}", greenBands.size, redBands.size)
    }

    /** Updating decoration on a fixed-bounds field with non-empty font features keeps its layout non-null
     * and records red underline pixels into the field's RenderNode on the very first draw. */
    @Test fun fixedBoundsDecorationUpdateWithFontFeaturesKeepsLayoutAndDrawsUnderline() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, value = "1234", features = "'tnum' 1"))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertNotNull("initial layout exists", text.layout)

        // Same bounds, newly decoded "'tnum' 1" string and placeholder change, turning on red underline.
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, flags = 2048, value = "1234",
            features = "'tnum' 1", placeholder = "num", decorationColor = 0xffff0000.toInt(), decorationThickness = 3f))))
        assertNotNull("layout must stay non-null after fixed-bounds style update", text.layout)
        val recorded = android.graphics.HardwareRenderer::class.java.getDeclaredMethod(
            "createHardwareBitmap", android.graphics.RenderNode::class.java,
            Int::class.javaPrimitiveType, Int::class.javaPrimitiveType
        ).invoke(null, fields.node(1)!!, 200, 64) as android.graphics.Bitmap
        var red = 0
        for (y in 0 until 64) for (x in 0 until 200) {
            val c = recorded.getPixel(x, y)
            if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) red++
        }
        recorded.recycle()
        assertTrue("recorded RenderNode from fixed-bounds told() must paint red underline (red=$red)", red > 50)
    }

    /** Decoration loops only draw lines intersecting the canvas clip (bounding work on large scrolled textareas). */
    @Config(shadows = [ScrollTouchTest.Host::class])
    @Test fun dottedDecorationLoopIsBoundedToVisibleClipOnLargeTextarea() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        val manyLines = (1..2000).joinToString("\n") { "line $it" }
        // flags = MULTILINE (1) | DECORATION_UNDERLINE (2048) | style=2 (dotted: 2 << 13 = 16384)
        fields.told(statement(listOf(Told(1, 0f, 0f, 240f, 200f, 1, flags = 1 or 2048 or (2 shl 13),
            value = manyLines, decorationColor = 0xffff0000.toInt(), decorationThickness = 3f))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        val l = text.layout!!
        assertEquals(2000, l.lineCount)
        val midY = l.getLineTop(1000)
        val bmp = android.graphics.Bitmap.createBitmap(240, 200, android.graphics.Bitmap.Config.ARGB_8888)
        var circles = 0
        val counting = object : android.graphics.Canvas(bmp) {
            override fun drawCircle(cx: Float, cy: Float, radius: Float, paint: android.graphics.Paint) {
                circles++
                super.drawCircle(cx, cy, radius, paint)
            }
        }
        counting.translate(0f, -midY.toFloat())
        text.draw(counting)
        var red = 0
        for (y in 0 until 200) for (x in 0 until 240) {
            val c = bmp.getPixel(x, y)
            if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) red++
        }
        bmp.recycle()
        assertTrue("scrolled viewport must show red dotted underline (red=$red)", red > 20)
        assertTrue("dotted loop must be bounded to visible lines, drew $circles circles", circles < 300)
    }

    /** A narrow span shorter than the dotted thickness (e.g. a single `i` narrower than `t`) still draws one centered dot. */
    @Test fun narrowDottedDecorationShorterThanThicknessDrawsOneCenteredDot() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        // flags = DECORATION_UNDERLINE (2048) | style=2 (dotted: 2 << 13 = 16384)
        // statement() uses 40px Inter-Regular where `i` is ~9px wide, shorter than 12px thickness.
        fields.told(statement(listOf(Told(1, 0f, 0f, 120f, 64f, 1, flags = 2048 or (2 shl 13),
            value = "i", decorationColor = 0xffff0000.toInt(), decorationThickness = 12f))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        val l = text.layout!!
        val spanWidth = l.getLineRight(0) - l.getLineLeft(0)
        assertTrue("expected narrow 'i' span ($spanWidth) shorter than 12px thickness", spanWidth > 0f && spanWidth <= 12f)
        val bmp = android.graphics.Bitmap.createBitmap(120, 64, android.graphics.Bitmap.Config.ARGB_8888)
        var circles = 0
        var drawnRadius = 0f
        val counting = object : android.graphics.Canvas(bmp) {
            override fun drawCircle(cx: Float, cy: Float, radius: Float, paint: android.graphics.Paint) {
                circles++
                drawnRadius = radius
                super.drawCircle(cx, cy, radius, paint)
            }
        }
        text.draw(counting)
        var red = 0
        for (y in 0 until 64) for (x in 0 until 120) {
            val c = bmp.getPixel(x, y)
            if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) red++
        }
        bmp.recycle()
        assertEquals("expected exactly one centered dot for narrow span", 1, circles)
        assertEquals("dot radius must match available span", spanWidth * 0.5f, drawnRadius, 0.01f)
        assertTrue("narrow dotted underline must draw red pixels (red=$red, span=$spanWidth)", red > 10)
    }

    /** An empty narrow read-only textarea (`keyListener == null`, `inputType == TYPE_NULL`) wraps its
     * placeholder across multiple lines and underlines every wrapped line, not only the first. */
    @Test fun readOnlyMultilinePlaceholderUnderlinesEveryWrappedLine() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        // flags = MULTILINE (1) | READONLY (8) | DECORATION_UNDERLINE (2048)
        fields.told(statement(listOf(Told(1, 0f, 0f, 120f, 200f, 1, flags = 1 or 8 or 2048, value = "",
            decorationColor = 0xffff0000.toInt(), decorationThickness = 3f,
            placeholder = "alpha beta gamma delta", hint = 0xff00aa00.toInt()))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        assertNull("read-only clears keyListener", text.keyListener)
        assertEquals("read-only sets inputType to TYPE_NULL", InputType.TYPE_NULL, text.inputType)
        val bmp = android.graphics.Bitmap.createBitmap(120, 200, android.graphics.Bitmap.Config.ARGB_8888)
        text.draw(android.graphics.Canvas(bmp))
        val redBands = mutableListOf<IntRange>()
        val greenBands = mutableListOf<IntRange>()
        for (y in 0 until 200) {
            var anyRed = false; var anyGreen = false
            for (x in 0 until 120) {
                val c = bmp.getPixel(x, y)
                val r = (c ushr 16) and 0xff; val g = (c ushr 8) and 0xff; val b = c and 0xff
                if (r > 200 && g < 40 && b < 40) anyRed = true
                if (g > 120 && r < 40 && b < 40) anyGreen = true
            }
            if (anyRed) {
                val last = redBands.lastOrNull()
                if (last != null && last.last == y - 1) redBands[redBands.lastIndex] = last.first..y else redBands.add(y..y)
            }
            if (anyGreen) {
                val last = greenBands.lastOrNull()
                if (last != null && last.last == y - 1) greenBands[greenBands.lastIndex] = last.first..y else greenBands.add(y..y)
            }
        }
        bmp.recycle()
        assertTrue("expected wrapped placeholder glyph bands >= 2, got $greenBands", greenBands.size >= 2)
        assertEquals("read-only multiline underlines ($redBands) must match wrapped hint glyph bands ($greenBands)", greenBands.size, redBands.size)
    }

    /** An empty bare input with a transparent `::placeholder` (`hint = 0`) and an opaque decoration
     * color still draws its underline; only Material's `FLOATED_LABEL` flag suppresses duplicate
     * hint decoration drawing. */
    @Test fun transparentPlaceholderStillDrawsOpaqueDecorationUnlessFloatedLabel() {
        fun countRed(flags: Int): Int {
            val fields = Fields(RuntimeEnvironment.getApplication())
            fields.told(statement(listOf(Told(1, 0f, 0f, 160f, 64f, 1, flags = flags, value = "",
                decorationColor = 0xffff0000.toInt(), decorationThickness = 4f,
                placeholder = "Docs", hint = 0))))
            val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
            val bmp = android.graphics.Bitmap.createBitmap(160, 64, android.graphics.Bitmap.Config.ARGB_8888)
            text.draw(android.graphics.Canvas(bmp))
            var red = 0
            for (y in 0 until 64) for (x in 0 until 160) {
                val c = bmp.getPixel(x, y)
                if (((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40) red++
            }
            bmp.recycle()
            return red
        }
        val bareRed = countRed(2048)
        assertTrue("bare input with transparent placeholder must still draw opaque red underline (red=$bareRed)", bareRed > 30)
        // FLOATED_LABEL (1 << 17) suppresses EditText's placeholder decoration so Material's label owns it.
        val floatedRed = countRed(2048 or (1 shl 17))
        assertEquals("floated Material label must suppress duplicate EditText hint underline", 0, floatedRed)
        // `currentcolor` (1 << 16) on a transparent placeholder resolves to alpha 0 -> draws nothing.
        val currentRed = countRed(2048 or (1 shl 16))
        assertEquals("currentcolor underline on transparent placeholder must draw nothing", 0, currentRed)
    }

    /** Independent underline and line-through strokes (e.g. parent red 3px underline + child
     * blue 4px line-through) both paint in their own colour, style and thickness. */
    @Test fun independentUnderlineAndStrikeDrawBothStrokes() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 64f, 1, flags = 2048 or 4096, value = "Docs",
            decorationColor = 0xffff0000.toInt(), decorationThickness = 3f,
            strikeColor = 0xff0000ff.toInt(), strikeThickness = 4f))))
        val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        val bmp = android.graphics.Bitmap.createBitmap(200, 64, android.graphics.Bitmap.Config.ARGB_8888)
        text.draw(android.graphics.Canvas(bmp))
        var red = 0
        var blue = 0
        for (y in 0 until 64) for (x in 0 until 200) {
            val c = bmp.getPixel(x, y)
            val r = (c ushr 16) and 0xff
            val g = (c ushr 8) and 0xff
            val b = c and 0xff
            if (r > 200 && g < 40 && b < 40) red++
            if (b > 200 && r < 40 && g < 40) blue++
        }
        bmp.recycle()
        assertTrue("expected red underline pixels (red=$red)", red > 40)
        assertTrue("expected blue line-through pixels (blue=$blue)", blue > 40)
    }

    /** A field's `text-underline-offset` (bit 22, the look's last word) sets its underline that far below the
     * baseline, the stroke's top there (CSS Text Decoration 4 §2.5), rather than at the font's position. */
    @Test fun anUnderlineOffsetSetsTheLineBelowTheBaseline() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fun redRows(flags: Int, offset: Float): List<Int> {
            fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 120f, 1, flags = flags, value = "Docs",
                decorationColor = 0xffff0000.toInt(), decorationThickness = 2f, underlineOffset = offset))))
            val text = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
            val bmp = android.graphics.Bitmap.createBitmap(200, 120, android.graphics.Bitmap.Config.ARGB_8888)
            text.draw(android.graphics.Canvas(bmp))
            val rows = (0 until 120).filter { y ->
                (0 until 200).any { x ->
                    val c = bmp.getPixel(x, y)
                    ((c ushr 16) and 0xff) > 200 && ((c ushr 8) and 0xff) < 40 && (c and 0xff) < 40
                }
            }
            bmp.recycle()
            return rows.map { it - text.baseline }
        }
        val atFont = redRows(2048, 0f)
        val offset = redRows(2048 or (1 shl 22), 20f)
        assertTrue("the font's underline is drawn ($atFont)", atFont.isNotEmpty())
        assertEquals("the offset line's top is 20px below the baseline ($offset)", 20, offset.first())
        assertEquals("a 2px line", 2, offset.size)
        assertTrue("the offset moves the line ($atFont, $offset)", offset.first() > atFont.last())
    }

    @Implements(Native::class, isInAndroidSdk = false)
    class ComposingHost {
        companion object {
            @JvmStatic @Implementation fun __staticInitializer__() {}
            val events = ArrayList<String>()
            @JvmStatic @Implementation fun fieldInput(id: Int, generation: Int, kind: Int) {}
            @JvmStatic @Implementation fun fieldSelected(id: Int, generation: Int, start: Int, end: Int) {}
            @JvmStatic @Implementation fun fieldScrolled(id: Int, generation: Int, x: Int, y: Int) {}
            @JvmStatic @Implementation fun fieldFocused(id: Int, generation: Int, focused: Boolean) {
                events.add("focus:$id:$focused")
            }
            @JvmStatic @Implementation fun fieldComposing(id: Int, generation: Int, composing: Boolean, value: String) {
                events.add("compose:$id:$composing:$value")
            }
            @JvmStatic @Implementation fun fieldEdited(id: Int, generation: Int, seq: Int, value: String, start: Int, end: Int, composing: Boolean) {
                events.add("edit:$id:$value:$composing")
            }
            @JvmStatic @Implementation fun fieldAction(id: Int, generation: Int, action: Int) {
                events.add("action:$id:$action")
            }
        }
    }

    /** Two fields told to the reader, "seed" and empty, the first holding the focus with its caret at the end, and
     * nothing heard yet. */
    private fun twoFields(): Triple<Fields, EditText, EditText> {
        ComposingHost.events.clear()
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val fields = Fields(activity)
        val root = FrameLayout(activity).apply { addView(fields, FrameLayout.LayoutParams(400, 400)) }
        activity.setContentView(root)
        fields.told(statement(listOf(
            Told(1, 0f, 0f, 200f, 48f, 1, value = "seed"),
            Told(2, 0f, 60f, 200f, 48f, 1, value = ""),
        )))
        val first = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as EditText
        val second = (fields.getChildAt(1) as FrameLayout).getChildAt(0) as EditText
        first.requestFocus()
        first.setSelection(first.length())
        ShadowLooper.idleMainLooper()
        ComposingHost.events.clear()
        return Triple(fields, first, second)
    }

    @Config(shadows = [ComposingHost::class])
    @Test fun compositionStartPrecedesFirstEditAndEndFollowsCommittingEdit() {
        val (_, first, second) = twoFields()
        val ime = requireNotNull(first.onCreateInputConnection(EditorInfo()))
        assertTrue(ime.setComposingText("n", 1))
        ShadowLooper.idleMainLooper()
        assertTrue(ime.setComposingText("に", 1))
        ShadowLooper.idleMainLooper()
        assertTrue(ime.commitText("日", 1))
        ShadowLooper.idleMainLooper()
        assertEquals(
            listOf("compose:1:true:seedn", "edit:1:seedn:true", "edit:1:seedに:true", "edit:1:seed日:false", "compose:1:false:seed日"),
            ComposingHost.events,
        )

        // finishComposingText ends composition with no edit.
        ComposingHost.events.clear()
        assertTrue(ime.setComposingText("か", 1))
        ShadowLooper.idleMainLooper()
        assertTrue(ime.finishComposingText())
        ShadowLooper.idleMainLooper()
        assertEquals(
            listOf("compose:1:true:seed日か", "edit:1:seed日か:true", "compose:1:false:seed日か"),
            ComposingHost.events,
        )

        // Cancelling with empty setComposingText delivers the edit before composition end.
        ComposingHost.events.clear()
        assertTrue(ime.setComposingText("x", 1))
        ShadowLooper.idleMainLooper()
        assertTrue(ime.setComposingText("", 1))
        ShadowLooper.idleMainLooper()
        assertEquals(
            listOf("compose:1:true:seed日かx", "edit:1:seed日かx:true", "edit:1:seed日か:false", "compose:1:false:seed日か"),
            ComposingHost.events,
        )

        // Moving focus to another field flushes a pending commit before telling exact2 focus moved.
        ComposingHost.events.clear()
        assertTrue(ime.setComposingText("y", 1))
        ShadowLooper.idleMainLooper()
        ComposingHost.events.clear()
        assertTrue(ime.commitText("Y", 1))
        second.requestFocus()
        ShadowLooper.idleMainLooper()
        assertEquals(
            listOf("edit:1:seed日かY:false", "compose:1:false:seed日かY", "focus:2:true"),
            ComposingHost.events,
        )
    }

    @Config(shadows = [ComposingHost::class])
    @Test fun compositionsBegunAndEndedInOneTurnAreEachTold() {
        val (_, first, _) = twoFields()
        val ime = requireNotNull(first.onCreateInputConnection(EditorInfo()))
        assertTrue(ime.setComposingText("に", 1))
        assertTrue(ime.commitText("日", 1))
        assertTrue(ime.commitText("A", 1))
        assertTrue(ime.setComposingText("か", 1))
        ShadowLooper.idleMainLooper()
        assertEquals(
            listOf(
                "compose:1:true:seedに", "edit:1:seedに:true", "edit:1:seed日:false", "compose:1:false:seed日",
                "edit:1:seed日A:false", "compose:1:true:seed日Aか", "edit:1:seed日Aか:true",
            ),
            ComposingHost.events,
        )
    }

    /** API 33's `TextAttribute` overloads and API 34's `replaceText`, which a keyboard may call instead. */
    @Config(sdk = [34], shadows = [ComposingHost::class])
    @Test fun theOverloadsWithATextAttributeAreToldAsTheOthersAre() {
        val (_, first, _) = twoFields()
        val ime = requireNotNull(first.onCreateInputConnection(EditorInfo()))
        val attribute = TextAttribute.Builder().build()
        assertTrue(ime.setComposingText("に", 1, attribute))
        assertTrue(ime.commitText("日", 1, attribute))
        assertTrue(ime.setComposingRegion(4, 5, attribute))
        assertTrue(ime.replaceText(4, 5, "本", 1, attribute))
        assertTrue(ime.setComposingText("か", 1, attribute))
        ShadowLooper.idleMainLooper()
        assertEquals(
            listOf(
                "compose:1:true:seedに", "edit:1:seedに:true", "edit:1:seed日:false", "compose:1:false:seed日",
                "compose:1:true:seed日", "edit:1:seed本:false", "compose:1:false:seed本",
                "compose:1:true:seed本か", "edit:1:seed本か:true",
            ),
            ComposingHost.events,
        )
    }

    @Config(shadows = [ComposingHost::class])
    @Test fun aCompositionEndsWhereItStandsWhenItsFieldLosesTheFocusOrTakesNoMoreText() {
        val (fields, first, second) = twoFields()
        fun compose(text: String) {
            ComposingHost.events.clear()
            assertTrue(requireNotNull(first.onCreateInputConnection(EditorInfo())).setComposingText(text, 1))
            ShadowLooper.idleMainLooper()
        }
        val ends = listOf(
            "a tap on another field" to { second.requestFocus(); first.requestFocus() },
            "exact2's blur" to { fields.blur(); fields.focus(1) },
            "read-only" to { fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 8, value = first.text.toString())))) },
            "disabled" to { fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, flags = 4, value = first.text.toString())))) },
        )
        var text = "seed"
        for ((how, end) in ends) {
            compose("に")
            text += "に"
            assertEquals(how, listOf("compose:1:true:$text", "edit:1:$text:true"), ComposingHost.events)
            ComposingHost.events.clear()
            end()
            // exact2's own blur or statement is told nothing while it is applied: a call into exact2 then could apply
            // another statement inside it.
            if (how != "a tap on another field") assertEquals(how, emptyList<String>(), ComposingHost.events)
            ShadowLooper.idleMainLooper()
            assertEquals(how, "compose:1:false:$text", ComposingHost.events.firstOrNull())
            assertEquals(how, text, first.text.toString())
            assertEquals(how, -1, BaseInputConnection.getComposingSpanStart(first.text))
            fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, value = text), Told(2, 0f, 60f, 200f, 48f, 1, value = ""))))
            fields.focus(1)
            first.setSelection(first.length())
            ShadowLooper.idleMainLooper()
        }
    }

    /** exact2's blur ends a composition and tells it once the turn is over. A keyboard that calls again in that turn,
     * after exact2 gave the field the focus back, is told after that end: its edits are not the ended composition's. */
    @Config(shadows = [ComposingHost::class])
    @Test fun aKeyboardsCallAfterAnEndNotYetToldFollowsThatEnd() {
        for (composes in listOf(true, false)) {
            val (fields, first, _) = twoFields()
            assertTrue(requireNotNull(first.onCreateInputConnection(EditorInfo())).setComposingText("に", 1))
            ShadowLooper.idleMainLooper()
            ComposingHost.events.clear()
            fields.blur()
            fields.focus(1)
            val ime = requireNotNull(first.onCreateInputConnection(EditorInfo()))
            if (composes) assertTrue(ime.setComposingText("か", 1))
            assertTrue(ime.commitText("日", 1))
            ShadowLooper.idleMainLooper()
            val next = if (composes) listOf("compose:1:true:seedにか", "edit:1:seedにか:true", "edit:1:seedに日:false", "compose:1:false:seedに日")
            else listOf("edit:1:seedに日:false")
            assertEquals("composes $composes", listOf("compose:1:false:seedに") + next, ComposingHost.events)
        }
    }

    @Implements(android.view.inputmethod.InputMethodManager::class)
    class DeferredImm : org.robolectric.shadows.ShadowInputMethodManager() {
        companion object {
            var refuseNext = 0
            var shows = 0
        }

        @Implementation
        override fun showSoftInput(view: View?, flags: Int): Boolean {
            shows++
            if (refuseNext > 0) {
                refuseNext--
                return false
            }
            return super.showSoftInput(view, flags)
        }
    }

    @Config(shadows = [ScrollTouchTest.Host::class])
    @Test fun focusOpensKeyboardThroughFieldAndRetriesAfterAttachAndWindowFocus() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val imm = activity.getSystemService(android.view.inputmethod.InputMethodManager::class.java)
        val shadowImm = org.robolectric.Shadows.shadowOf(imm)

        // Focus requested while detached keeps its pending keyboard until the view attaches to a focused window.
        val detached = Fields(activity)
        detached.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, value = ""))))
        detached.focus(1, keyboard = true)
        assertFalse("detached focus does not drop keyboard before attach", shadowImm.isSoftInputVisible)

        activity.setContentView(detached)
        // Attaching to an already-focused window must open the keyboard once child FieldText attaches,
        // without requiring a separate onWindowFocusChanged(true) callback.
        ShadowLooper.idleMainLooper()
        assertTrue("field keeps focus on attach", detached.text(1)!!.isFocused)
        assertTrue("pending keyboard opens after child attaches", shadowImm.isSoftInputVisible)

        // leaving() clears pending focus and prevents onWindowFocusChanged(true) from replaying it while away.
        detached.blur()
        val leaving = Fields(activity)
        leaving.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, value = ""))))
        leaving.focus(1, keyboard = true)
        leaving.leaving()
        activity.setContentView(leaving)
        leaving.onWindowFocusChanged(true)
        ShadowLooper.idleMainLooper()
        assertFalse("leaving() prevented window focus from replaying wanted keyboard", shadowImm.isSoftInputVisible)
    }

    @Config(shadows = [ScrollTouchTest.Host::class, DeferredImm::class])
    @Test fun focusRetriesShowSoftInputOnNextTurnAndBlurCancelsTheRetry() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val fields = Fields(activity)
        activity.setContentView(fields)
        fields.told(statement(listOf(Told(1, 0f, 0f, 200f, 48f, 1, value = ""))))
        val imm = activity.getSystemService(android.view.inputmethod.InputMethodManager::class.java)
        val shadowImm = org.robolectric.Shadows.shadowOf(imm)

        DeferredImm.shows = 0
        DeferredImm.refuseNext = 1
        fields.focus(1, keyboard = true)
        assertTrue(fields.text(1)!!.isFocused)
        assertFalse("refused showSoftInput waits for the next looper turn", shadowImm.isSoftInputVisible)
        ShadowLooper.idleMainLooper()
        assertTrue("posted retry opens the keyboard once the field is served", shadowImm.isSoftInputVisible)
        assertEquals(2, DeferredImm.shows)

        // Blurring before the retry runs cancels it so the keyboard stays hidden.
        fields.blur()
        DeferredImm.shows = 0
        DeferredImm.refuseNext = 1
        fields.focus(1, keyboard = true)
        fields.blur()
        ShadowLooper.idleMainLooper()
        assertFalse("blur cancelled the pending showSoftInput retry", shadowImm.isSoftInputVisible)
        assertEquals(1, DeferredImm.shows)

        // Requesting focus for a not-yet-told field cancels a pending showSoftInput retry for the previous field.
        fields.blur()
        DeferredImm.shows = 0
        DeferredImm.refuseNext = 1
        fields.focus(1, keyboard = true)
        fields.focus(99, keyboard = true)
        ShadowLooper.idleMainLooper()
        assertFalse("focus(missing) cancelled prior field's pending retry", shadowImm.isSoftInputVisible)
        assertEquals(1, DeferredImm.shows)

        // If both immediate and posted attempts were refused before window focus arrived, window focus retries.
        DeferredImm.shows = 0
        DeferredImm.refuseNext = 2
        fields.focus(1, keyboard = true)
        ShadowLooper.idleMainLooper()
        assertFalse("still waiting for window focus", shadowImm.isSoftInputVisible)
        fields.onWindowFocusChanged(true)
        assertTrue("window focus opens pending keyboard", shadowImm.isSoftInputVisible)
        assertEquals(3, DeferredImm.shows)
    }

    @Config(shadows = [ScrollTouchTest.Host::class])
    @Test fun hostedFieldViewTakesRotationAndScaleFromDrawnMatrixAndLeavesShearUpright() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        activity.intent.putExtra("warm", "0")
        val view = ExactView(activity, false) {}
        val fields = Fields(activity).also { it.adopted(view) }
        val root = FrameLayout(activity)
        root.addView(view, FrameLayout.LayoutParams(400, 400))
        root.addView(fields, FrameLayout.LayoutParams(400, 400))
        activity.setContentView(root)
        fields.told(statement(listOf(Told(1, 50f, 30f, 100f, 40f, 1, value = "hi"))))
        val text = fields.text(1)!!
        val port = text.parent as Fields.Port
        val node = fields.node(1)!!

        // 1. Scale (2, 1) at (50, 30): 100×40 field drawn 200×40 wide scales the view and port.
        val scaleM = android.graphics.Matrix().apply { setScale(2f, 1f); postTranslate(50f, 30f) }
        view.nativeOrigins.record(null, listOf(PaintedOrigins.Placement(node, 0f, 0f, matrix = scaleM)))
        fields.place()
        assertEquals(0f, text.pivotX, 1e-4f)
        assertEquals(0f, text.pivotY, 1e-4f)
        assertEquals(0f, text.rotation, 1e-4f)
        assertEquals(2f, text.scaleX, 1e-4f)
        assertEquals(1f, text.scaleY, 1e-4f)
        assertEquals(200, port.width)
        assertEquals(40, port.height)
        assertEquals(50f, port.translationX + text.translationX, 1e-3f)
        assertEquals(30f, port.translationY + text.translationY, 1e-3f)

        // 2. Rotate 90deg CW about (0, 0) placed at (60, 20): local (100, 40) lands in [20..60] × [20..120].
        val rotM = android.graphics.Matrix().apply { setRotate(90f); postTranslate(60f, 20f) }
        view.nativeOrigins.record(null, listOf(PaintedOrigins.Placement(node, 0f, 0f, matrix = rotM)))
        fields.place()
        assertEquals(90f, text.rotation, 1e-3f)
        assertEquals(1f, text.scaleX, 1e-4f)
        assertEquals(1f, text.scaleY, 1e-4f)
        assertEquals(40, port.width)
        assertEquals(100, port.height)
        assertEquals(20f, port.translationX, 1e-3f)
        assertEquals(20f, port.translationY, 1e-3f)
        assertEquals(40f, text.translationX, 1e-3f)
        assertEquals(0f, text.translationY, 1e-3f)

        // 3. Horizontal reflection scale(-1, 1) keeps rotation=0 and scaleX=-1.
        val flipM = android.graphics.Matrix().apply { setScale(-1f, 1f); postTranslate(150f, 30f) }
        view.nativeOrigins.record(null, listOf(PaintedOrigins.Placement(node, 0f, 0f, matrix = flipM)))
        fields.place()
        assertEquals(0f, text.rotation, 1e-4f)
        assertEquals(-1f, text.scaleX, 1e-4f)
        assertEquals(1f, text.scaleY, 1e-4f)
        assertEquals(100, port.width)
        assertEquals(50f, port.translationX, 1e-3f)
        assertEquals(100f, text.translationX, 1e-3f)

        // 4. Shear skewX(20deg) leaves the EditText upright and unscaled at its box corner.
        val shearM = android.graphics.Matrix().apply { setSkew(0.36397f, 0f); postTranslate(50f, 30f) }
        view.nativeOrigins.record(null, listOf(PaintedOrigins.Placement(node, 0f, 0f, matrix = shearM)))
        fields.place()
        assertEquals(0f, text.rotation, 1e-4f)
        assertEquals(1f, text.scaleX, 1e-4f)
        assertEquals(1f, text.scaleY, 1e-4f)
        assertEquals(100, port.width)
        assertEquals(40, port.height)
        assertEquals(50f, port.translationX, 1e-3f)
        assertEquals(30f, port.translationY, 1e-3f)
    }
}

