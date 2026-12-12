package dev.exact.canvas

import android.app.Activity
import android.view.inputmethod.BaseInputConnection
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
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.abs

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FieldRangeTest {
    private fun told(
        value: String,
        x: Float = 24f,
        y: Float = 60f,
        w: Float = 360f,
        h: Float = 64f,
        state: Int = 1,
        flags: Int = 0,
        align: Int = 0,
        keyboard: Int = 0,
        caret: Int = 0,
        edit: Int = 0,
    ): IntArray = FieldsTest.statement(
        listOf(
            FieldsTest.Companion.Told(
                id = 1, x = x, y = y, w = w, h = h, state = state,
                flags = flags, value = value, align = align, keyboard = keyboard,
                revision = 1, caret = caret, edit = edit,
            )
        )
    )

    private fun read(fields: Fields, start: Int, end: Int, generation: Int = 0): FloatArray? {
        val out = FloatArray(4)
        return if (fields.rangeFrame(1, generation, start, end, out)) out else null
    }

    @Test fun singleLineCaretsAndRangesMatchLiveLayout() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        val value = "hello @alice world"
        fields.told(told(value, x = 24f, y = 60f, w = 360f, h = 64f, caret = 6))
        val edit = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as FieldText
        val layout = requireNotNull(edit.layout)
        val fm = edit.paint.fontMetrics
        val expectedHeight = fm.descent - fm.ascent
        val expectedTop = 60f + edit.baseline + fm.ascent - edit.scrollY

        val c0 = requireNotNull(read(fields, 0, 0))
        val c6 = requireNotNull(read(fields, 6, 6))
        val cEnd = requireNotNull(read(fields, value.length, value.length))
        val word = requireNotNull(read(fields, 6, 12))

        assertEquals(0f, c0[2], 0.01f)
        assertEquals(0f, c6[2], 0.01f)
        assertEquals(0f, cEnd[2], 0.01f)
        assertEquals(expectedHeight, c6[3], 0.5f)
        assertEquals(expectedTop, c6[1], 1f)
        assertEquals(24f + layout.getPrimaryHorizontal(0) - edit.scrollX, c0[0], 1f)
        assertEquals(24f + layout.getPrimaryHorizontal(6) - edit.scrollX, c6[0], 1f)
        assertEquals(24f + layout.getPrimaryHorizontal(value.length) - edit.scrollX, cEnd[0], 1f)
        assertTrue("offset 6 past offset 0: ${c6[0]} vs ${c0[0]}", c6[0] > c0[0] + 20f)
        assertTrue("end past offset 6: ${cEnd[0]} vs ${c6[0]}", cEnd[0] > c6[0] + 40f)
        assertEquals(c6[0], word[0], 1f)
        assertEquals(c6[1], word[1], 0.5f)
        assertEquals(c6[3], word[3], 0.5f)
        assertEquals(layout.getPrimaryHorizontal(12) - layout.getPrimaryHorizontal(6), word[2], 1.5f)

        // Out-of-bounds, reversed and mismatched generation return unavailable.
        assertNull(read(fields, -1, 2))
        assertNull(read(fields, 8, 6))
        assertNull(read(fields, 0, value.length + 1))
        assertNull(read(fields, 6, 6, generation = 1))
    }

    @Test fun emptySingleLineInputReturnsStartCaret() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        fields.told(told("", x = 30f, y = 40f, w = 240f, h = 64f))
        val c0 = requireNotNull(read(fields, 0, 0))
        assertEquals(0f, c0[2], 0.01f)
        assertTrue(c0[3] > 10f)
        assertTrue("x inside field: ${c0[0]}", c0[0] >= 29f && c0[0] <= 271f)
        assertTrue("y inside field: ${c0[1]}", c0[1] >= 30f && c0[1] + c0[3] <= 114f)
    }

    @Test fun horizontalScrollAndAlignmentAndRtlFollowLiveEditText() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        val longText = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
        fields.told(told(longText, x = 20f, y = 50f, w = 160f, h = 64f, caret = 2))
        val edit = (fields.getChildAt(0) as FrameLayout).getChildAt(0) as FieldText
        edit.scrollTo(0, 0)
        val before = requireNotNull(read(fields, 20, 20))
        edit.scrollTo(120, 0)
        val after = requireNotNull(read(fields, 20, 20))
        assertEquals(before[0] - 120f, after[0], 1.5f)

        // Right-aligned single-line text sits in the right half of the box.
        val rightFields = Fields(RuntimeEnvironment.getApplication())
        rightFields.told(told("abc", x = 10f, y = 20f, w = 320f, h = 64f, align = 2))
        val rightEdit = (rightFields.getChildAt(0) as FrameLayout).getChildAt(0) as FieldText
        val r0 = requireNotNull(read(rightFields, 0, 0))
        val r3 = requireNotNull(read(rightFields, 3, 3))
        assertEquals(10f + rightEdit.layout.getPrimaryHorizontal(0) - rightEdit.scrollX, r0[0], 1f)
        assertTrue("r3 > r0: ${r3[0]} vs ${r0[0]}", r3[0] > r0[0] + 10f)
        assertTrue("right-aligned in right half: ${r0[0]}", r0[0] > 170f)

        // Centered single-line text sits away from both edges.
        val centerFields = Fields(RuntimeEnvironment.getApplication())
        centerFields.told(told("abc", x = 10f, y = 20f, w = 320f, h = 64f, align = 1))
        val centerEdit = (centerFields.getChildAt(0) as FrameLayout).getChildAt(0) as FieldText
        val m0 = requireNotNull(read(centerFields, 0, 0))
        assertEquals(10f + centerEdit.layout.getPrimaryHorizontal(0) - centerEdit.scrollX, m0[0], 1f)
        assertTrue("centered: ${m0[0]}", m0[0] > 80f && m0[0] < 240f)

        // RTL single-line text runs right-to-left and keeps one baseline across fast-path and StaticLayout reads.
        val rtlValue = "\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd"
        val rtlFields = Fields(RuntimeEnvironment.getApplication())
        rtlFields.told(told(rtlValue, x = 10f, y = 20f, w = 320f, h = 64f, flags = 512, align = 2, caret = rtlValue.length))
        val rtl0 = requireNotNull(read(rtlFields, 0, 0))
        val rtl4 = requireNotNull(read(rtlFields, 4, 4))
        val rtlEnd = requireNotNull(read(rtlFields, rtlValue.length, rtlValue.length))
        val rtlWord = requireNotNull(read(rtlFields, 0, 4))
        assertTrue("RTL offset 0 right of offset 4: ${rtl0[0]} vs ${rtl4[0]}", rtl0[0] > rtl4[0])
        assertTrue("RTL offset 4 right of end: ${rtl4[0]} vs ${rtlEnd[0]}", rtl4[0] > rtlEnd[0])
        assertEquals("RTL offset 0 and end share live line0Baseline", rtlEnd[1], rtl0[1], 0.01f)
        assertEquals("RTL offset 4 and end share live line0Baseline", rtlEnd[1], rtl4[1], 0.01f)
        assertEquals("RTL range and end share live line0Baseline", rtlEnd[1], rtlWord[1], 0.01f)
    }

    @Test fun refusesPasswordNumberUnplacedAndComposing() {
        val pw = Fields(RuntimeEnvironment.getApplication())
        pw.told(told("secret", flags = 2))
        assertNull("password refused", read(pw, 1, 1))

        val num = Fields(RuntimeEnvironment.getApplication())
        num.told(told("12345", keyboard = 4))
        assertNull("number input refused", read(num, 1, 1))

        // inputmode="numeric" on a plain text input (KEYBOARD_HINT = 1024) stays allowed.
        val numericHint = Fields(RuntimeEnvironment.getApplication())
        numericHint.told(told("12345", flags = 1024, keyboard = 4))
        assertNotNull("plain text with numeric inputmode allowed", read(numericHint, 1, 1))

        val unplaced = Fields(RuntimeEnvironment.getApplication())
        unplaced.told(told("hello", state = 0))
        assertNull("unplaced refused", read(unplaced, 1, 1))

        // Composing text refuses rangeFrame until composition ends.
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val comp = Fields(activity)
        activity.setContentView(comp)
        comp.told(told("hello"))
        val edit = (comp.getChildAt(0) as FrameLayout).getChildAt(0) as FieldText
        assertNotNull(read(comp, 2, 2))
        BaseInputConnection.setComposingSpans(edit.editableText)
        edit.text.replace(5, 5, "a")
        // Trigger snapshot refresh through told/scroll/flush.
        comp.told(told("helloa", edit = 1))
        assertNull("composing refused", read(comp, 2, 2))
        BaseInputConnection.removeComposingSpans(edit.editableText)
        comp.told(told("helloa", edit = 1))
        assertNotNull("available again after composition ends", read(comp, 2, 2))
    }

    @Config(shadows = [ScrollTouchTest.Host::class])
    @Test fun readableFromBackgroundThreadAndSupportsMultilineTextarea() {
        val fields = Fields(RuntimeEnvironment.getApplication())
        val multi = "first line here\nsecond @mention line"
        fields.told(told(multi, x = 12f, y = 30f, w = 240f, h = 200f, flags = 1))
        val line1 = requireNotNull(read(fields, 0, 5))
        val line2 = requireNotNull(read(fields, 23, 31))
        val both = requireNotNull(read(fields, 0, 31))
        assertTrue("second line below first: ${line2[1]} vs ${line1[1]}", line2[1] > line1[1] + 10f)
        assertTrue("multi-line union taller than one line", both[3] > line1[3] * 1.5f)

        // Static JNI entry point reads cleanly from a background thread without blocking main.
        val prev = Fields.active
        Fields.active = fields
        try {
            val out = FloatArray(4)
            var ok = false
            val done = CountDownLatch(1)
            Thread {
                ok = Fields.rangeFrame(1, 0, 23, 31, out)
                done.countDown()
            }.start()
            assertTrue(done.await(5, TimeUnit.SECONDS))
            assertTrue(ok)
            assertTrue(abs(out[0] - line2[0]) < 0.01f && abs(out[1] - line2[1]) < 0.01f)
        } finally {
            Fields.active = prev
        }
    }
}
