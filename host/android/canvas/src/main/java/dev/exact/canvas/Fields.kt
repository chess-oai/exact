package dev.exact.canvas

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Matrix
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
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * The app's text fields (LLP 1115.001 D8). Each `input` of a text type and each `textarea` is the framework's own
 * [EditText], with no background of its own, over the container exact2 paints for it. The IME and its composition,
 * autofill, the selection handles, the magnifier, the floating toolbar and the spell checker are the platform's,
 * because the field is. `host/painted/src/presenter/hosted.rs` is exact2's side and has the words that cross.
 *
 * **Where a field is.** exact2 lays it out and says, with each stream, where its content box was painted, under
 * which clip, and among which scroller's rows ([told], [Native.fields]). The view is put there for real (its
 * handles, its magnifier and the keyboard's cursor anchor are placed by the view's own position), inside a [Port]
 * the size of its clip, and it moves with its scroller as the reader moves the scroller's rows ([place]).
 *
 * **How it is drawn.** Not by the view system: this layout draws nothing, as [Natives] draws none of its views.
 * Each field's own drawing is recorded into a [RenderNode] that the stream draws in the field's place (op 28, kind
 * 4), so the field stacks in tree order with what exact2 paints and is clipped as its box is. A field that
 * invalidates (a caret that blinks, a character typed) has only its node recorded again.
 *
 * **Whose a touch is.** The reader's view takes every touch ([ExactView.onTouchEvent]). One that lands where a field
 * is drawn is held until exact2 says what is under the point ([Native.under]): if it is a field, the touch is that
 * field's from its down on ([touch], [under]), in the coordinates of the field as it is drawn, turned or sheared
 * with its box ([intoField]), and exact2 hears none of it, only the focus the field then takes. A
 * drag that begins on a field still scrolls the list around it ([Scrolling] cancels the touch in the field), unless
 * the field asked to keep it ([keeps]: a selection or a caret being dragged), as in a ScrollView.
 *
 * **Whose the text is.** The field's, while the person edits it. Every edit is counted and told ([flush],
 * [Native.fieldEdited]); exact2 says back the count it has reached beside the value the app shows. A value told is
 * taken only when it answers the newest edit and differs from what the field holds: then the text is replaced, in
 * place, and the keyboard starts over. A value that is the field's own changes nothing, so a composition stands.
 *
 * **The app's value never ends a composition** (LLP 1115.000 §5, ruling 6; LLP 1115.001 D8 as corrected). The field
 * says when its text begins to compose ([flush], [Native.fieldComposing], before the edit that began it) and when
 * that ends (after any edit that ended it, so `compositionend` follows the committing `input`), each at the input
 * connection's call that made it; each edit says whether the text composes after it. While it composes exact2 holds
 * a value the app writes and tells the field its own text, so nothing here is replaced; when the composition ends,
 * committed or cancelled, exact2 tells the value it held, the last one, after the app has heard the text and
 * `compositionend`. The action key commits what is composing first, as a person means by it, and a field that
 * loses the focus ([finish]) or is made read-only or disabled ([style]) ends its composition where it stands. Not
 * seen on a phone (`QUEUE.md`): the rule is held at exact2's side (`presenter/hosted_tests.rs`).
 */
internal class Fields(context: Context) : FrameLayout(context) {
    /** What a field shows through: its box within its clip, in the reader's view. A drawing-less layout of that size,
     * so that the platform, which hides a selection handle outside the field's ancestors, hides one the clip cuts, and
     * gives a drag over another field to that field ([position]). */
    class Port(context: Context) : FrameLayout(context) {
        init { clipChildren = false; setWillNotDraw(true) }
        override fun dispatchDraw(canvas: Canvas) {}
    }

    /** One hosted field: exact2's node [id], its view, and the node its drawing is recorded into. */
    class Field(val id: Int, val port: Port, val text: FieldText, val node: RenderNode) {
        var generation = 0
        /** Bit 0: it was painted and has a place; bit 1: it takes no touch and no focus. */
        var flags = 0
        /** The scroller whose rows it was painted among (0: none): its view moves as they do. */
        var group = 0
        /** Its content box where the last stream painted it, and its clip there (a negative width: none). */
        var x = 0f; var y = 0f; var w = 0; var h = 0
        var clipX = 0f; var clipY = 0f; var clipW = -1f; var clipH = -1f
        /** Where its view is now, in the reader's view: [x], [y] moved as its scroller's rows are. */
        var atX = 0f; var atY = 0f
        /** Its look as exact2 last told it: the words, compared whole. */
        var look: IntArray? = null
        /** The count of the person's edits here, and the last told to exact2. */
        var edits = 0
        var answered = 0
        var edited = false
        var moved = false
        /** Whether its text composes, as exact2 was last told. */
        var composing = false
        /** The revision of the last selection a command set, as applied. */
        var select = 0
        /** What the action key says it does ([Native.fieldAction]'s numbers), and whether Enter breaks a line. */
        var action = 0
        var multiline = false
        /** The input type [style] last chose from the field's look, even while read-only clears `text.inputType`. */
        var rawInputType = 0
        /** Whether the field is read-only (`READONLY`) or suppresses the soft keyboard (`READONLY` or `NO_KEYBOARD`). */
        var readonly = false
        var noKeyboard = false
        /** The colours of its caret and of its handles, and those its drawables were last given. */
        var caret = 0
        var accent = 0
        var tinted = 0L
        var dirty = true
    }

    /** The view that reads the host now: the one whose stream draws the fields and whose scrollers move them. */
    var view: ExactView? = null
    /** Asked to draw a frame after a field's node was recorded again (no new stream). */
    var frame: () -> Unit = {}

    private val fields = HashMap<Int, Field>()
    private val byView = HashMap<View, Field>()
    private val ranges = ConcurrentHashMap<Int, FieldRange.Snapshot>()
    private val fieldVis = android.graphics.RectF()
    private val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
    /** The reader is changing a field itself (a value exact2 told, a focus it asked for): nothing to tell back. */
    private var quiet = false
    /** The field that holds the focus, and the one exact2 asked the focus for before it was told of it. */
    private var focused: Field? = null
    private var wanted = 0
    private var wantedKeyboard = true
    private var wantedPreventScroll = false
    private var pendingIme = 0
    private var showSeq = 0
    private var scheduled = false
    private var flushing = false
    /** `x_log_fields=1` (exact2's EXACT_LOG_FIELDS): each edit told to exact2, with the composing region, to the log. */
    private val log = android.system.Os.getenv("EXACT_LOG_FIELDS") == "1"

    init {
        clipChildren = false
        // Laid out, attached and focusable, but drawn only through their nodes.
        setWillNotDraw(true)
    }

    override fun dispatchDraw(canvas: Canvas) {}

    override fun onDescendantInvalidated(child: View, target: View) {
        val f = byView[target] ?: return
        f.dirty = true
        if (scheduled) return
        scheduled = true
        Choreographer.getInstance().postFrameCallback {
            scheduled = false
            if (refresh()) frame()
        }
    }

    /** Record every changed field's drawing again; whether any was. */
    private fun refresh(): Boolean {
        var any = false
        for (f in fields.values) if (f.dirty) { record(f); any = true }
        return any
    }

    /** [f]'s own drawing into its node. The view system applies a view's scroll before it draws it; drawn by hand,
     * the field's (a long line scrolled along, a textarea scrolled down) is applied here. */
    private fun record(f: Field) {
        f.dirty = false
        if (f.w <= 0 || f.h <= 0) return
        f.text.computeScroll()
        f.node.setPosition(0, 0, f.w, f.h)
        val c = f.node.beginRecording(f.w, f.h)
        c.translate(-f.text.scrollX.toFloat(), -f.text.scrollY.toFloat())
        f.text.draw(c)
        f.node.endRecording()
        snapshotRange(f)
    }

    /** Publish an immutable geometry snapshot of [f] for exact2's `rangeFrame` queries. */
    private fun snapshotRange(f: Field) {
        val snap = FieldRange.capture(f, ranges[f.id])
        if (snap != null) ranges[f.id] = snap else ranges.remove(f.id)
    }

    /** Measure UTF-16 range `[start, end]` for hosted field [id] at [generation] into [out] (px). */
    internal fun rangeFrame(id: Int, generation: Int, start: Int, end: Int, out: FloatArray): Boolean {
        val snap = ranges[id] ?: return false
        if (snap.generation != generation) return false
        return snap.measure(start, end, out)
    }

    /** The node op 28 draws for field [id] (main thread). */
    fun node(id: Int): RenderNode? = fields[id]?.node

    /** Field [id]'s own view, where the accessibility tree has the field ([Access], LLP 1115.001 D13). */
    fun text(id: Int): FieldText? = fields[id]?.text

    /** A stream draws field [id] (op 28, seen while the stream is ingested, before anything of it is drawn). Android
     * frees the drawing of a node that left the render tree, as a field's does when a paint leaves its row out (it
     * was out of its scroller's port): drawn again, the field is recorded again. */
    fun drawn(id: Int) {
        val f = fields[id] ?: return
        if (f.dirty || !f.node.hasDisplayList()) record(f)
    }

    /** Every field's node, for a row recorded on another thread: one map shared until a field comes or goes. */
    private var nodes: Map<Int, RenderNode>? = null
    fun snapshot(): Map<Int, RenderNode> = nodes ?: fields.mapValues { it.value.node }.also { nodes = it }

    /** The fields leave the window: their reader is being made again (the activity starts after a stop), or their
     * activity goes. A field that loses the focus that way has not lost it in the app: exact2 is told nothing, and
     * asks the reader that comes for the focus and the keyboard again ([focus]). */
    fun leaving() { away = true; wanted = 0; pendingIme = 0; showSeq++; if (active === this) active = null }
    private var away = false

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // Child FieldText views attach after this ViewGroup's own callback in ViewGroup.dispatchAttachedToWindow.
        if (!away && wanted != 0) post { if (!away && wanted != 0) focus(wanted, wantedKeyboard, wantedPreventScroll) }
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!hasWindowFocus || away) return
        if (wanted != 0) focus(wanted, wantedKeyboard, wantedPreventScroll)
        else if (pendingIme != 0) {
            val f = fields[pendingIme]
            if (f != null && f.text.isFocused && !f.noKeyboard) showKeyboard(f) else pendingIme = 0
        }
    }

    /** The reader was made again: its stream draws these nodes anew, and Android has discarded what they held. */
    fun adopted(by: ExactView) {
        view = by
        away = false
        active = this
        by.nativeOrigins.tracksFields = fields.isNotEmpty()
        for (f in fields.values) { f.dirty = true; snapshotRange(f) }
    }

    // What exact2 says.

    /**
     * exact2's statement of its fields ([Native.fields]), taken before the stream it came with is drawn: a count, then
     * for each field its id, generation, flags and scroller; its box and its clip as float bits; the edit it answers
     * and the value as of it; its look ([LOOK] words) and five strings. A field it leaves out is gone.
     */
    fun told(w: IntArray) {
        if (w.isEmpty()) return
        val began = if (log) System.nanoTime() else 0L
        val had = fields.size
        val seen = HashSet<Int>(w[0])
        var i = 1
        while (i + HEAD <= w.size) {
            val id = w[i]; val generation = w[i + 1]
            val (value, look) = string(w, i + HEAD)
            val (placeholder, afterHint) = string(w, look + LOOK)
            val (autocomplete, afterFill) = string(w, afterHint)
            val (family, afterFamily) = string(w, afterFill)
            val (axes, afterAxes) = string(w, afterFamily)
            val (features, end) = string(w, afterAxes)
            seen.add(id)
            var f = fields[id]
            // A view made for a field exact2 already knows (the activity was made again) starts at exact2's count
            // of its edits, and so takes the value told with it.
            if (f == null) f = make(id, generation).also { it.edits = w[i + 12]; it.answered = it.edits }
            // Its node is another row's item now (LLP 1078): the view starts over, with nothing of the last one's.
            else if (f.generation != generation) renew(f, generation)
            val placed = w[i + 2] and PLACED != 0
            val shown = placed && f.flags and PLACED == 0
            f.flags = w[i + 2]; f.group = w[i + 3]
            f.text.inert = f.flags and INERT != 0
            f.text.ownsDrops = f.flags and DROP_OWN != 0
            // A field with no place (its row was not painted) has no box to tell: it keeps the size it had.
            val nw = if (placed) max(0, fl(w[i + 6]).roundToInt()) else f.w
            val nh = if (placed) max(0, fl(w[i + 7]).roundToInt()) else f.h
            val sized = nw != f.w || nh != f.h
            if (placed) { f.x = fl(w[i + 4]); f.y = fl(w[i + 5]) }
            f.w = nw; f.h = nh
            f.clipX = fl(w[i + 8]); f.clipY = fl(w[i + 9]); f.clipW = fl(w[i + 10]); f.clipH = fl(w[i + 11])
            val words = w.copyOfRange(look, end)
            if (!words.contentEquals(f.look)) {
                f.look = words
                // Setting an input type sets the text again: no edit of the person's.
                quiet = true
                try { style(f, w, look, placeholder, autocomplete, family, axes, features) } finally { quiet = false }
            }
            if (sized || (f.w > 0 && f.h > 0 && f.text.layout == null)) size(f) else if (shown) f.dirty = true
            position(f)
            // The value answers the field's newest edit, or it is older than what the person has typed since.
            val current = w[i + 12] == f.edits
            if (current) {
                if (value != f.text.text.toString()) replace(f, value, f.answered != f.edits)
                if (!f.composing) f.answered = f.edits
            }
            val rev = w[look + 15]
            if (rev != f.select) {
                f.select = rev
                if (current) select(f, w[look + 16], w[look + 17])
            }
            if (f.dirty) record(f) else snapshotRange(f)
            i = end
        }
        if (fields.size > seen.size) for (f in fields.values.filter { !seen.contains(it.id) }) release(f)
        view?.nativeOrigins?.tracksFields = fields.isNotEmpty()
        if (wanted != 0) fields[wanted]?.let { focus(it.id, wantedKeyboard, wantedPreventScroll) }
        if (log && fields.size != had) Log.i(TAG, "fields: ${w[0]} told, $had held before, ${(System.nanoTime() - began) / 1000} us")
    }

    private fun make(id: Int, generation: Int): Field {
        val text = bare(FieldText(context))
        text.node = id
        text.pivotX = 0f; text.pivotY = 0f
        if (log) text.heard = { Log.i(TAG, "field $id keyboard: $it") }
        val port = Port(context)
        port.addView(text, LayoutParams(1, 1, Gravity.TOP or Gravity.LEFT))
        addView(port, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT, Gravity.TOP or Gravity.LEFT))
        val f = Field(id, port, text, RenderNode("exact field"))
        f.generation = generation
        fields[id] = f
        byView[text] = f
        nodes = null
        listen(f)
        return f
    }

    /** What the field tells: its edits and its selection (as they settle, [flush]), the focus it takes or loses, its
     * action key and a hardware keyboard's Enter and Tab. */
    private fun listen(f: Field) {
        f.text.scrolled = { x, y ->
            if (fields[f.id] === f) {
                snapshotRange(f)
                if (f.multiline) Exact.fieldScrolled(f.id, f.generation, x, y)
            }
        }
        val text = f.text
        text.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: android.text.Editable?) {
                if (quiet) return
                // Counted now: a value exact2 tells for an older count is not for this text.
                f.edits++
                f.edited = true
                later()
            }
        })
        text.selected = { _, _ -> if (!quiet) { f.moved = true; later() } }
        // Any IME call is real input (a backspace in an empty field included, which changes nothing it reports):
        // a held state lets go (LLP 1122 D8). A call that began or ended a composition is told at once, so two in one
        // turn of the loop are two (a word committed and the next begun).
        text.asked = { Exact.fieldInput(f.id, f.generation, 0); if (composes(f) != f.composing) flush() else later() }
        // Before the call: edits before a composition begins are told before it, and so is the end of one exact2 has
        // not heard yet ([finish] and [style] tell it once the turn is over), which the call is not part of.
        text.editing = { marks -> if (f.composing != composes(f) || marks && !f.composing && (f.edited || f.moved)) flush() }
        text.setOnFocusChangeListener { _, has ->
            if (has) {
                // What the person did in the field before is told before the focus moves; a move exact2 made ([quiet])
                // is told nothing, and its edits wait for the turn.
                if (flushing && !quiet) flush()
                focused = f
                tint(f)
                if (!quiet && !away) Exact.fieldFocused(f.id, f.generation, true)
                return@setOnFocusChangeListener
            }
            if (!away) finish(f)
            // The port a covered field kept for its focus ([position]) is emptied once the platform is done moving it.
            post { if (fields[f.id] === f && !f.text.isFocused) position(f) }
            if (focused === f) {
                focused = null
                // Told once the turn is over, and only when no other field took the focus: a tap from one field to
                // the next is one move of the focus to exact2, not a loss and then a gain (which would put the
                // keyboard away between them).
                if (!quiet && !away) post {
                    if (flushing) flush()
                    if (focused == null && !away && fields[f.id] === f) Exact.fieldFocused(f.id, f.generation, false)
                }
            }
        }
        text.setOnEditorActionListener { _, id, event ->
            // A textarea's Enter breaks its line, which is the field's own to do; the action key its `enterkeyhint`
            // names (no key event) is told, and its line break, unless prevented, is exact2's.
            if (f.multiline && (event != null || f.action == 0)) return@setOnEditorActionListener false
            // A hardware keyboard's Enter arrives down and then up: the down acts.
            if (event != null && event.action != KeyEvent.ACTION_DOWN) return@setOnEditorActionListener true
            val action = when (id) {
                EditorInfo.IME_ACTION_DONE -> DONE; EditorInfo.IME_ACTION_GO -> GO; EditorInfo.IME_ACTION_NEXT -> NEXT
                EditorInfo.IME_ACTION_PREVIOUS -> PREVIOUS; EditorInfo.IME_ACTION_SEARCH -> SEARCH
                EditorInfo.IME_ACTION_SEND -> SEND
                // Enter with no action named (a hardware keyboard's): what the field's own key does.
                else -> f.action
            }
            // The key commits what is composing, so a value the app writes for it (a field cleared as it submits)
            // is not held behind a word the keyboard still has marked. Avoid `restartInput` here so Gboard's active
            // InputConnection is not torn down mid-action; `replace` restarts only if the action rewrites the buffer.
            if (BaseInputConnection.getComposingSpanStart(text.editableText) >= 0) {
                text.clearComposingText()
                imm.updateSelection(text, text.selectionStart, text.selectionEnd, -1, -1)
            }
            flush()
            Exact.fieldAction(f.id, f.generation, action)
            true
        }
        text.setOnKeyListener { _, code, event ->
            val keys = view?.keys
            if (event.action == KeyEvent.ACTION_UP) {
                if (keys?.up(event) == true) { view?.turned(); return@setOnKeyListener true }
                return@setOnKeyListener keys == null && code == KeyEvent.KEYCODE_TAB &&
                    !event.isCtrlPressed && !event.isAltPressed && !event.isMetaPressed
            }
            // Any key down is real input, which lets a held state go (LLP 1122 D8).
            if (event.action == KeyEvent.ACTION_DOWN) {
                if (event.repeatCount == 0) keys?.forget(event)
                val ime = event.flags and (KeyEvent.FLAG_SOFT_KEYBOARD or KeyEvent.FLAG_KEEP_TOUCH_MODE) != 0
                val kind = if (ime || event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) 0 else 2
                Exact.fieldInput(f.id, f.generation, kind)
            }
            if (code != KeyEvent.KEYCODE_TAB || event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) return@setOnKeyListener false
            // Tab is the page's: exact2 moves the focus through its own order, which knows the painted controls.
            if (event.action == KeyEvent.ACTION_DOWN) {
                keys?.record(event, "Tab" to "Tab")
                flush()
                Exact.fieldAction(f.id, f.generation, if (event.isShiftPressed) BACKTAB else TAB)
            }
            true
        }
    }

    /** What the fields changed is told when this turn of the loop is over: a keyboard changes the text and then the
     * selection, in one batch, and exact2 hears the two as one edit. */
    private fun later() {
        if (flushing) return
        flushing = true
        post { flush() }
    }

    /** Whether [f]'s text has a composing span. */
    private fun composes(f: Field) = BaseInputConnection.getComposingSpanStart(f.text.text) >= 0

    /** Tell exact2 each field's edit, or its selection where only that moved, as they stand now: composition start
     * before the edit that began it (so exact2 holds the app's value while it composes), and composition end after
     * any edit that ended it (so `compositionend` follows the committing `input` and precedes held-value write-back). */
    private fun flush() {
        flushing = false
        for (f in fields.values) {
            val e = f.text.text
            val composing = composes(f)
            if (composing && !f.composing) {
                f.composing = true
                Exact.fieldComposing(f.id, f.generation, true, e.toString())
            }
            if (f.edited || f.moved) {
                snapshotRange(f)
                val (start, end) = ordered(f.text.selectionStart, f.text.selectionEnd)
                if (f.edited) {
                    if (log) Log.i(TAG, "field ${f.id} edit ${f.edits}: ${e.length} units, selection $start..$end, composing " +
                        "${BaseInputConnection.getComposingSpanStart(e)}..${BaseInputConnection.getComposingSpanEnd(e)}")
                    Exact.fieldEdited(f.id, f.generation, f.edits, e.toString(), start, end, composing)
                } else Exact.fieldSelected(f.id, f.generation, start, end)
                f.edited = false; f.moved = false
            }
            if (!composing && f.composing) {
                f.composing = false
                snapshotRange(f)
                Exact.fieldComposing(f.id, f.generation, false, e.toString())
            } else if (composing) {
                ranges.remove(f.id)
            }
        }
    }

    /** [f] lost the focus and composes no more, its text kept as it stands, as the input method manager finishes the
     * composition of a connection it stops serving: exact2 hears its edits so far and then the end, at once when the
     * person moved the focus, and once the turn is over when exact2 did ([quiet]: a statement or a blur is being
     * applied, and a call into exact2 now could apply another inside it). */
    private fun finish(f: Field) {
        BaseInputConnection.removeComposingSpans(f.text.editableText ?: return)
        if (!f.composing) return
        if (quiet) later() else flush()
    }

    /** A value of the app's that is not the field's: the text is replaced where it stands, so the field keeps its
     * undo, and the caret stays where it was among the text after it, or else as far from the start. The keyboard
     * starts over: a composition does not outlive the text it was composing. exact2 tells no such value while the
     * field composes (it holds the app's until the composition ends), so this ends one only where a value crossed
     * the field's word that it had begun. The field's filters are the person's
     * limits, not the app's: its `maxlength`, and the characters its keyboard's kind admits (a number field's key
     * listener drops a "." the app sets, and the caret was then put past the end of what was left: a crash, seen on
     * a Pixel with Shelf's own test of its pages field). */
    private fun replace(f: Field, value: String, filtered: Boolean) {
        val e = f.text.editableText ?: return
        val old = e.toString()
        val start = f.text.selectionStart; val end = f.text.selectionEnd
        var prefix = 0
        val limit = min(old.length, value.length)
        while (prefix < limit && old[prefix] == value[prefix]) prefix++
        var suffix = 0
        while (suffix < limit - prefix && old[old.lastIndex - suffix] == value[value.lastIndex - suffix]) suffix++
        val oldEnd = old.length - suffix
        val newEnd = value.length - suffix
        fun at(offset: Int) = when {
            offset < 0 -> value.length
            !filtered -> if (offset <= old.length && value.endsWith(old.substring(offset)))
                value.length - (old.length - offset) else min(offset, value.length)
            offset <= prefix -> offset
            offset < oldEnd -> min(offset, newEnd)
            else -> newEnd + (offset - oldEnd)
        }
        quiet = true
        try {
            BaseInputConnection.removeComposingSpans(e)
            val filters = e.filters
            e.filters = arrayOf()
            e.replace(0, e.length, value)
            e.filters = filters
            val n = e.length
            val a = min(at(start), n); val b = min(at(end), n)
            if (filtered) f.text.setSelection(a, b) else f.text.setSelection(min(a, b), max(a, b))
        } finally { quiet = false }
        if (f.text.isFocused) imm.restartInput(f.text)
        // Where the caret is now, for the app's next `input`.
        f.moved = true
        later()
    }

    /** A selection a command of the app's set (`setSelectionRange`, `select()`). */
    private fun select(f: Field, start: Int, end: Int) {
        val n = f.text.length()
        quiet = true
        try { f.text.setSelection(start.coerceIn(0, n), end.coerceIn(0, n)) } finally { quiet = false }
    }

    private fun renew(f: Field, generation: Int) {
        f.generation = generation
        f.edits = 0; f.answered = 0; f.edited = false; f.moved = false; f.select = 0; f.composing = false
        quiet = true
        // A new text and a new history: nothing of the last item's is undone into this one.
        try { f.text.setText("") } finally { quiet = false }
    }

    private fun release(f: Field) {
        fields.remove(f.id)
        byView.remove(f.text)
        ranges.remove(f.id)
        nodes = null
        // A field that goes while it holds the focus (its page closed) hands the focus to the reader's own view
        // first. Removed with it, the platform gives the focus to the first field left in the window, which told
        // exact2 as a person's tap would: the page beneath came back with its search field focused and the keyboard
        // up (seen on a Pixel with Shelf: Save in the add form).
        if (f.text.isFocused) { yielded(f); hide() }
        if (focused === f) focused = null
        removeView(f.port)
        f.node.discardDisplayList()
        Extensions.webauthnField(f.text, false)
    }

    /** The field's look and its keyboard, from the look's words ([Native.fields]) and its five strings. */
    private fun style(f: Field, w: IntArray, at: Int, placeholder: String, autocomplete: String, family: String, axes: String, features: String) {
        val what = w[at]; val keyboard = w[at + 1]; val enter = w[at + 3]
        val text = f.text
        val multiline = what and MULTILINE != 0
        val multilineChanged = text.multiline != multiline
        f.multiline = multiline
        text.multiline = multiline
        val fixed = what and READONLY != 0
        val wasNoKeyboard = f.noKeyboard
        // `inputmode` on a text field is a keyboard hint only: installing a numeric or dialer
        // KeyListener on the EditText strips locale decimal commas and pasted punctuation.
        val keyboardHint = what and KEYBOARD_HINT != 0
        val hint = if (keyboardHint) inputType(what, keyboard, w[at + 2]) else null
        val hintChanged = text.imeInputType != hint
        text.imeInputType = hint
        val type = inputType(
            if (keyboardHint) what or NO_SUGGEST else what,
            if (keyboardHint) 0 else keyboard,
            if (keyboardHint) 0 else w[at + 2],
        )
        val typeChanged = f.rawInputType != type
        f.rawInputType = type
        // Read-only: it shows and selects, and takes no key and no keyboard. With no key listener its input type is
        // TYPE_NULL, and a TextView then selects nothing (`textCanBeSelected`), so it is made selectable as a
        // read-only TextView is: it focuses, selects and copies, and offers no cut and no paste. Guard redundant
        // setters while read-only so unrelated style updates do not restart input or clear selection; input-type
        // changes while read-only still preserve focus and selection. Leaving read-only restores the key listener,
        // interaction flags, focus and selection `setTextIsSelectable(false)` clears.
        val clearPassword = {
            if (what and PASSWORD == 0 && text.transformationMethod is android.text.method.PasswordTransformationMethod)
                text.transformationMethod = null
        }
        var restarted = false
        if (fixed) {
            val wasFocused = text.isFocused
            val selStart = text.selectionStart; val selEnd = text.selectionEnd
            if (typeChanged) {
                clearPassword()
                text.inputType = type
            }
            if (text.keyListener != null) text.keyListener = null
            val needSelect = !text.isTextSelectable
            if (needSelect || typeChanged) {
                if (needSelect) text.setTextIsSelectable(true)
                else if (text.movementMethod !is android.text.method.ArrowKeyMovementMethod)
                    text.movementMethod = android.text.method.ArrowKeyMovementMethod.getInstance()
                if (wasFocused && f.flags and INERT == 0 && !text.isFocused) text.requestFocus()
                if (selStart >= 0 && selEnd >= 0) {
                    val n = text.length()
                    text.setSelection(selStart.coerceIn(0, n), selEnd.coerceIn(0, n))
                }
            }
        } else if (f.readonly || text.isTextSelectable) {
            val wasFocused = text.isFocused
            val selStart = text.selectionStart; val selEnd = text.selectionEnd
            text.setTextIsSelectable(false)
            clearPassword()
            text.inputType = type
            restarted = true
            text.movementMethod = android.text.method.ArrowKeyMovementMethod.getInstance()
            text.isClickable = true
            text.isLongClickable = true
            if (f.flags and INERT == 0) {
                text.isFocusable = true
                text.isFocusableInTouchMode = true
                if (wasFocused && !text.isFocused) text.requestFocus()
            }
            if (selStart >= 0 && selEnd >= 0) {
                val n = text.length()
                text.setSelection(selStart.coerceIn(0, n), selEnd.coerceIn(0, n))
            }
        } else if (text.inputType != type || text.keyListener == null) {
            clearPassword()
            text.inputType = type
            restarted = true
        }
        if (!fixed && hintChanged && !restarted && text.isFocused) {
            imm.restartInput(text)
            if (f.composing) later()
        }
        f.readonly = fixed
        f.noKeyboard = fixed || keyboard == NO_KEYBOARD
        if (f.noKeyboard && !wasNoKeyboard && text.isFocused) hide()
        // Its type after its input type, which sets a password in a monospace face.
        face(text, fl(w[at + 11]), w[at + 12], what and ITALIC != 0, fl(w[at + 13]), fl(w[at + 14]), family, axes, features)
        f.action = when {
            enter in DONE..SEND -> enter
            f.multiline || enter == 1 -> 0
            // Unsaid: a search field searches and a field that submits goes; else the platform's own default for a
            // field, Next where another field follows it and Done where none does.
            keyboard == SEARCHES -> SEARCH
            what and SUBMITS != 0 -> GO
            what and FOLLOWED != 0 -> NEXT
            else -> DONE
        }
        val options = when (f.action) {
            DONE -> EditorInfo.IME_ACTION_DONE; GO -> EditorInfo.IME_ACTION_GO; NEXT -> EditorInfo.IME_ACTION_NEXT
            PREVIOUS -> EditorInfo.IME_ACTION_PREVIOUS; SEARCH -> EditorInfo.IME_ACTION_SEARCH
            SEND -> EditorInfo.IME_ACTION_SEND
            else -> EditorInfo.IME_ACTION_NONE
        }
        if (text.imeOptions != options) { text.imeOptions = options; if (text.isFocused) imm.restartInput(text) }
        val limit = w[at + 4]
        text.filters = if (limit >= 0) arrayOf<InputFilter>(InputFilter.LengthFilter(limit)) else arrayOf()
        val rtl = what and RTL != 0
        text.layoutDirection = if (rtl) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        text.textDirection = if (rtl) View.TEXT_DIRECTION_RTL else View.TEXT_DIRECTION_LTR
        text.gravity = (if (f.multiline) Gravity.TOP else Gravity.CENTER_VERTICAL) or
            when (w[at + 5]) { 1 -> Gravity.CENTER_HORIZONTAL; 2 -> Gravity.RIGHT; else -> Gravity.LEFT }
        text.setTextColor(w[at + 6])
        text.setHintTextColor(w[at + 7])
        text.highlightColor = w[at + 10]
        val decoLine = (if (what and DECORATION_UNDERLINE != 0) 1 else 0) or (if (what and DECORATION_STRIKE != 0) 2 else 0)
        val decoStyle = (what ushr DECORATION_STYLE_SHIFT) and 7
        val decoCurrentColor = what and DECORATION_CURRENT_COLOR != 0
        val floatedLabel = what and FLOATED_LABEL != 0
        val strikeStyle = (what ushr DECORATION_STRIKE_STYLE_SHIFT) and 7
        val strikeCurrentColor = what and DECORATION_STRIKE_CURRENT_COLOR != 0
        val decoColor = w[at + 18]
        val decoThickness = fl(w[at + 19])
        val strikeColor = w[at + 20]
        val strikeThickness = fl(w[at + 21])
        val underlineOffset = if (what and UNDERLINE_OFFSET != 0) fl(w[at + 22]) else null
        if (multilineChanged || text.floatedLabel != floatedLabel || text.decorationLine != decoLine ||
            text.decorationStyle != decoStyle || text.decorationCurrentColor != decoCurrentColor ||
            text.decorationColor != decoColor || text.decorationThickness != decoThickness ||
            text.strikeStyle != strikeStyle || text.strikeCurrentColor != strikeCurrentColor ||
            text.strikeColor != strikeColor || text.strikeThickness != strikeThickness ||
            text.underlineOffset != underlineOffset) {
            text.floatedLabel = floatedLabel
            text.decorationLine = decoLine
            text.decorationStyle = decoStyle
            text.decorationCurrentColor = decoCurrentColor
            text.decorationColor = decoColor
            text.decorationThickness = decoThickness
            text.strikeStyle = strikeStyle
            text.strikeCurrentColor = strikeCurrentColor
            text.strikeColor = strikeColor
            text.strikeThickness = strikeThickness
            text.underlineOffset = underlineOffset
            text.invalidate()
            f.dirty = true
        }
        f.caret = w[at + 8]; f.accent = w[at + 9]
        if (text.isFocused) tint(f)
        if (text.hint?.toString() != placeholder) text.hint = placeholder
        val off = what and DISABLED != 0
        if (text.isEnabled == off) text.isEnabled = !off
        // A field made read-only or disabled composes no more: its composition ends where it stands, and exact2 hears
        // the end once this statement is taken. Its span may be gone already: making the field selectable sets its
        // text again, which keeps no composing span.
        if ((fixed || off) && f.composing) {
            BaseInputConnection.removeComposingSpans(text.editableText)
            later()
        }
        text.showSoftInputOnFocus = !f.noKeyboard
        val hints = hints(autocomplete)
        text.importantForAutofill = if (autocomplete == "off") View.IMPORTANT_FOR_AUTOFILL_NO else View.IMPORTANT_FOR_AUTOFILL_AUTO
        text.setAutofillHints(*hints)
        Extensions.webauthnField(text, autocomplete.trim().substringAfterLast(' ') == "webauthn")
        f.dirty = true
    }

    /** The caret and the handles are the theme's own drawables, in the colours exact2 resolved. Given when the field
     * takes the focus, which is when it first shows either: four drawables a field are not loaded for a form's
     * every field as it opens. */
    private fun tint(f: Field) {
        val now = (f.caret.toLong() shl 32) or (f.accent.toLong() and 0xffffffffL)
        if (f.tinted == now + 1) return
        f.tinted = now + 1
        val text = f.text
        text.textCursorDrawable?.mutate()?.let { it.setTint(f.caret); text.textCursorDrawable = it }
        text.textSelectHandle?.mutate()?.let { it.setTint(f.accent); text.setTextSelectHandle(it) }
        text.textSelectHandleLeft?.mutate()?.let { it.setTint(f.accent); text.setTextSelectHandleLeft(it) }
        text.textSelectHandleRight?.mutate()?.let { it.setTint(f.accent); text.setTextSelectHandleRight(it) }
    }

    private fun size(f: Field) {
        val w = max(1, f.w); val h = max(1, f.h)
        f.text.layoutParams = LayoutParams(w, h, Gravity.TOP or Gravity.LEFT)
        f.text.measure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY))
        f.text.layout(0, 0, w, h)
        f.dirty = true
    }

    /** Each field where the stream draws it now: where it was painted, moved as its scroller's rows are (the reader
     * moves them itself between exact2's paints, [Scrolling]) and turned or scaled with its box's matrix. Called after
     * every stream and every such move. */
    fun place() {
        for (f in fields.values) if (f.group != 0 || f.flags and PLACED != 0) position(f)
    }

    private fun position(f: Field) {
        val inert = f.flags and INERT != 0
        if (f.text.isFocusable == inert || f.text.isFocusableInTouchMode == inert) {
            // A field that is covered while it holds the focus (a route was pushed over its own) gives the focus up
            // itself, before it stops being focusable. Left to the platform, a view that can no longer hold the
            // focus drops it with the keyboard still up and still connected to it: the page on top then sat under
            // a keyboard that typed into the field beneath, and Back left the page before it closed the keyboard
            // (seen on a Pixel with Shelf: search, then a tap on a result).
            if (inert && f.text.isFocused) { yielded(f); hide() }
            f.text.isFocusable = !inert; f.text.isFocusableInTouchMode = !inert
        }
        f.port.importantForAccessibility =
            if (inert || f.flags and PLACED == 0) IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else IMPORTANT_FOR_ACCESSIBILITY_AUTO
        if (f.flags and PLACED == 0) {
            // Not painted (its row is out of the page's view): it keeps its view, its focus and its keyboard, out of
            // sight, as a field scrolled out of a ScrollView does, its port with it.
            f.atX = -(f.w + AWAY); f.atY = f.y
            if (f.port.translationX != f.atX) f.port.translationX = f.atX
            if (f.port.translationY != f.atY) f.port.translationY = f.atY
            if (f.text.translationX != 0f) f.text.translationX = 0f
            if (f.text.translationY != 0f) f.text.translationY = 0f
            if (f.text.rotation != 0f) f.text.rotation = 0f
            if (f.text.scaleX != 1f) f.text.scaleX = 1f
            if (f.text.scaleY != 1f) f.text.scaleY = 1f
            ranges.remove(f.id)
            return
        }
        val gx = if (f.group != 0) view?.groupOffsetX(f.group) ?: 0f else 0f
        val gy = if (f.group != 0) view?.groupOffsetY(f.group) ?: 0f else 0f
        f.atX = (f.x + gx).roundToInt().toFloat()
        f.atY = (f.y + gy).roundToInt().toFloat()
        // Decompose the drawn matrix into turn and scale about the view's corner (0, 0), leaving only a shear
        // upright (LLP 1055.000 D5: Android views rotate and scale, never shear).
        var canTransform = false
        var rot = 0f; var sx = 1f; var sy = 1f; var mx = f.atX; var my = f.atY
        if (view?.nativeOrigins?.transform(f.node, fieldToReader) == true) {
            fieldToReader.getValues(fieldMatrixValues)
            val a = fieldMatrixValues[Matrix.MSCALE_X]; val c = fieldMatrixValues[Matrix.MSKEW_X]
            val b = fieldMatrixValues[Matrix.MSKEW_Y]; val d = fieldMatrixValues[Matrix.MSCALE_Y]
            val p0 = fieldMatrixValues[Matrix.MPERSP_0]; val p1 = fieldMatrixValues[Matrix.MPERSP_1]
            val lx = hypot(a, b); val ly = hypot(c, d)
            val det = a * d - b * c
            if (abs(p0) <= 1e-6f && abs(p1) <= 1e-6f &&
                lx > 1e-4f && ly > 1e-4f &&
                abs(det) > 1e-6f * lx * ly &&
                abs(a * c + b * d) <= 1e-3f * lx * ly) {
                canTransform = true
                mx = fieldMatrixValues[Matrix.MTRANS_X]
                my = fieldMatrixValues[Matrix.MTRANS_Y]
                if (det < 0f && abs(b) <= 1e-4f * lx && a < 0f) {
                    rot = 0f; sx = -lx; sy = ly
                } else {
                    rot = Math.toDegrees(atan2(b.toDouble(), a.toDouble())).toFloat()
                    sx = lx; sy = if (det < 0f) -ly else ly
                }
                if (abs(rot) < 1e-4f) rot = 0f
                if (abs(sx - 1f) < 1e-4f) sx = 1f
                if (abs(sy - 1f) < 1e-4f) sy = 1f
            }
        }
        // The port is the field's box within its clip: Android gives a drag to the frontmost view under it that takes
        // drags, and looks no further than that view's children, so a port larger than its field would keep a drag
        // from the fields under it (LLP 1094.001 D5)
        var left = f.atX; var top = f.atY; var right = f.atX + f.w; var bottom = f.atY + f.h
        if (f.group != 0 && view?.hasParentGroup(f.group) == true &&
            view?.fieldVisible(f.node, f.w.toFloat(), f.h.toFloat(), fieldVis) == true) {
            if (fieldVis.isEmpty) { left = 0f; top = 0f; right = 0f; bottom = 0f }
            else { left = fieldVis.left; top = fieldVis.top; right = fieldVis.right; bottom = fieldVis.bottom }
        } else {
            if (canTransform) {
                fieldVis.set(0f, 0f, f.w.toFloat(), f.h.toFloat())
                fieldToReader.mapRect(fieldVis)
                left = fieldVis.left; top = fieldVis.top; right = fieldVis.right; bottom = fieldVis.bottom
            }
            if (f.clipW >= 0f) {
                left = max(left, f.clipX); top = max(top, f.clipY)
                right = min(right, f.clipX + f.clipW); bottom = min(bottom, f.clipY + f.clipH)
            }
        }
        val width = (right - left).roundToInt()
        val height = (bottom - top).roundToInt()
        val visible = width > 0 && height > 0
        // Android takes focus away when the port has no size. While the field is completely covered, keep
        // a focused port one pixel wide and high outside the reader, where it cannot draw or receive a drag.
        // The text's translation below still places its cursor at the field. Clear the port on blur.
        val retained = if (f.text.isFocused) 1 else 0
        val px = if (visible) left.roundToInt() else -retained
        val py = if (visible) top.roundToInt() else -retained
        val pw = if (visible) width else retained
        val ph = if (visible) height else retained
        val lp = f.port.layoutParams
        if (lp.width != pw || lp.height != ph || f.port.right != pw || f.port.bottom != ph) {
            // Update the clip port's bounds directly so scroll-edge clipping does not trigger ViewRootImpl layout.
            lp.width = pw; lp.height = ph
            f.port.setLeftTopRightBottom(0, 0, pw, ph)
        }
        val pxf = px.toFloat(); val pyf = py.toFloat()
        if (f.port.translationX != pxf) f.port.translationX = pxf
        if (f.port.translationY != pyf) f.port.translationY = pyf
        if (f.text.pivotX != 0f) f.text.pivotX = 0f
        if (f.text.pivotY != 0f) f.text.pivotY = 0f
        if (f.text.rotation != rot) f.text.rotation = rot
        if (f.text.scaleX != sx) f.text.scaleX = sx
        if (f.text.scaleY != sy) f.text.scaleY = sy
        val txf = mx - pxf; val tyf = my - pyf
        if (f.text.translationX != txf) f.text.translationX = txf
        if (f.text.translationY != tyf) f.text.translationY = tyf
        snapshotRange(f)
    }

    // The focus and the keyboard.

    /** exact2 asks focus for field [id] ([Requests], kind 6): the field takes the focus and shows its keyboard when
     * [keyboard] is true and the field accepts one; otherwise any open keyboard is hidden without blurring the field.
     * A field the reader has not been told of yet takes it when it is. */
    fun focus(id: Int, keyboard: Boolean = true, preventScroll: Boolean = false) {
        wanted = id
        wantedKeyboard = keyboard
        wantedPreventScroll = preventScroll
        pendingIme = 0
        showSeq++
        val f = fields[id] ?: return
        if (!f.text.isFocused) {
            quiet = true
            val took = try { f.text.takeFocus(preventScroll) } finally { quiet = false }
            if (!took) {
                if (!keyboard || f.noKeyboard) hide()
                return
            }
        }
        if (keyboard && !f.noKeyboard) {
            if (!f.text.isAttachedToWindow) return
            wanted = 0
            showKeyboard(f)
        } else {
            wanted = 0
            hide()
        }
    }

    /** Show the soft keyboard bound to [f]'s editor: calling `windowInsetsController.show(ime())` before
     * `InputMethodManager` has started input on a newly focused `EditText` opens the IME on `DecorView`'s dummy
     * `InputConnection`, dropping keystrokes until `ViewRootImpl` rebinds it. */
    private fun showKeyboard(f: Field) {
        val token = ++showSeq
        pendingIme = 0
        if (tryShowKeyboard(f)) return
        pendingIme = f.id
        post {
            if (showSeq != token || away || fields[f.id] !== f || !f.text.isFocused || f.noKeyboard) return@post
            if (tryShowKeyboard(f)) pendingIme = 0
        }
    }

    private fun tryShowKeyboard(f: Field): Boolean {
        if (!imm.isActive(f.text)) imm.restartInput(f.text)
        if (imm.showSoftInput(f.text, 0)) return true
        if (android.os.Build.VERSION.SDK_INT >= 30 && imm.isActive(f.text)) {
            f.text.windowInsetsController?.show(WindowInsets.Type.ime())
            return true
        }
        return false
    }

    /** exact2 says no hosted field holds the focus: the one that did lets go of it and the keyboard goes. Where
     * exact2 wants no keyboard at all ([down]) it goes whether or not a field is known to hold the focus: one that
     * lost it by another road may have left its keyboard up. */
    fun blur(down: Boolean = true) {
        wanted = 0
        pendingIme = 0
        showSeq++
        val f = focused
        if (f != null) yielded(f)
        if (f != null || down) hide()
    }

    /** [f] lets go of the focus because exact2 took it away, so exact2 is told nothing. The reader's own view takes
     * the focus where it can, so keys go on to exact2. */
    private fun yielded(f: Field) {
        pendingIme = 0
        showSeq++
        quiet = true
        try { if (view?.requestFocus() != true) f.text.clearFocus() } finally { quiet = false }
        if (focused === f) focused = null
    }

    private fun hide() { pendingIme = 0; showSeq++; imm.hideSoftInputFromWindow(windowToken, 0) }

    /** A drag put the keyboard away ([Dismissal]): the field that holds the focus lets go of it, which exact2 hears
     * as the person's, and the keyboard goes. */
    fun dismiss() {
        clearFocusOnly()
        hide()
    }

    /** Clear the focused field's focus without sending a second `hideSoftInputFromWindow` while a controlled drag
     * animation finishes (LLP 1039 D11). */
    fun clearFocusOnly() {
        val f = focused
        if (f != null && view?.requestFocus() != true) f.text.clearFocus()
    }

    /** A surface of the top layer is over the page ([on]), or no longer ([Surfaces], LLP 1115.001 D10). Under one
     * the page is inert, so no field can take the focus, whatever would hand it one: a hardware key ends touch mode,
     * and the platform then focuses the window's first focusable view, which is a field (seen on a Pixel: Tab in an
     * alert put a caret in the field under its scrim, and the keyboard rose when the alert closed). exact2 refuses
     * such a focus too (`Presenter::reader_field_focused`); this keeps the view from taking it at all. */
    fun covered(on: Boolean) {
        descendantFocusability = if (on) FOCUS_BLOCK_DESCENDANTS else FOCUS_AFTER_DESCENDANTS
        if (on) blur()
    }

    // Touches.

    private var state = NONE
    private var target: Field? = null
    private val held = ArrayList<Pair<MotionEvent, Boolean?>>()
    /** The touch being held or routed, counted: an answer for one that ended is not taken for the next. */
    var serial = 0
        private set
    /** The field asked its parents not to take its touch (it drags a selection or its caret): the list around it
     * does not scroll under it, as a ScrollView's does not. */
    var keeps = false
        private set

    override fun requestDisallowInterceptTouchEvent(disallow: Boolean) {
        keeps = disallow
        super.requestDisallowInterceptTouchEvent(disallow)
    }

    private val fieldToReader = Matrix()
    private val readerToField = Matrix()
    private val fieldMatrixValues = FloatArray(9)
    private val point = FloatArray(2)

    /** Field [f]'s own coordinates from the reader's view, into [readerToField]: through the matrix the stream drew the
     * field's node under, so that in a box a `rotate`, `scale` or `transform` turns or shears, a touch is where the
     * field is drawn; by its corner where no stream placed the node. */
    private fun intoField(f: Field) {
        val drawn = view?.nativeOrigins?.transform(f.node, fieldToReader) == true && fieldToReader.invert(readerToField)
        if (!drawn) readerToField.setTranslate(-f.atX, -f.atY)
    }

    /** Whether field [f]'s drawing (within its clip) holds a point of the reader's view. */
    private fun holds(f: Field, x: Float, y: Float): Boolean {
        if (f.flags and (PLACED or INERT) != PLACED) return false
        if (f.clipW >= 0f && !(x >= f.clipX && y >= f.clipY && x < f.clipX + f.clipW && y < f.clipY + f.clipH)) return false
        intoField(f)
        point[0] = x; point[1] = y
        readerToField.mapPoints(point)
        return point[0] >= 0f && point[1] >= 0f && point[0] < f.w && point[1] < f.h
    }

    /**
     * A touch event of the reader's view: whether it is a field's to have, so that exact2 does not hear it. A down
     * where a field is drawn is held, with what follows it, until exact2 says what is under it ([under]).
     */
    fun touch(e: MotionEvent, primary: Boolean? = null): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            drop()
            if (fields.values.none { holds(it, e.x, e.y) }) return false
            serial++
            keeps = false
            state = HOLDING
            held.add(MotionEvent.obtain(e) to primary)
            return true
        }
        when (state) {
            HOLDING -> held.add(MotionEvent.obtain(e) to primary)
            OWNED -> {
                send(e)
                if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) { state = NONE; target = null }
            }
            else -> return false
        }
        return true
    }

    /**
     * exact2's answer for touch [serial]: the hosted field under it, or 0. A field's, the touch goes to that field
     * from its down, which is the one drawn on top where fields' drawings overlap (a box turned or sheared over
     * another); anything else's (the field is under a bar, a sheet), it goes to exact2 as any touch does.
     * [scrolls] takes each held event after the down before the field or exact2 has it, as a live event is taken
     * ([Scrolling.next]): once it says the scroll has the touch, what is left is not theirs, and the scroll has
     * cancelled the touch where it was ([cancel]).
     */
    fun under(serial: Int, field: Int, scrolls: () -> Boolean = { false }): Boolean {
        if (serial != this.serial || state != HOLDING) return false
        val f = fields[field]?.takeIf { it.flags and (PLACED or INERT) == PLACED }
        val events = ArrayList(held)
        held.clear()
        val own = f != null
        if (f != null) {
            target = f
            state = OWNED
            Exact.fieldInput(f.id, f.generation, 1)
        } else { state = NONE; target = null }
        var scrolled = false
        for ((k, item) in events.withIndex()) {
            val (e, primary) = item
            scrolled = scrolled || (k > 0 && scrolls())
            if (scrolled) { e.recycle(); continue }
            if (own) {
                send(e)
                if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) { state = NONE; target = null }
            } else view?.fingers?.relay(e, primary)
            e.recycle()
        }
        return own
    }

    /** A scroll took the touch ([Scrolling]): the field's touch is cancelled, or what was held is let go. Whether
     * the touch was a field's (exact2 then has nothing to cancel). */
    fun cancel(): Boolean {
        when (state) {
            NONE -> return false
            OWNED -> {
                val now = android.os.SystemClock.uptimeMillis()
                val e = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
                target?.text?.dispatchTouchEvent(e)
                e.recycle()
            }
        }
        drop()
        return true
    }

    private fun drop() {
        for ((e, _) in held) e.recycle()
        held.clear()
        state = NONE; target = null
    }

    /** [e] to the touch's field, in the field's own coordinates ([intoField]). */
    private fun send(e: MotionEvent) {
        val f = target ?: return
        val own = MotionEvent.obtain(e)
        intoField(f)
        own.transform(readerToField)
        f.text.dispatchTouchEvent(own)
        own.recycle()
    }

    private fun fl(bits: Int) = java.lang.Float.intBitsToFloat(bits)

    /** The string at [at]: its bytes' count, then UTF-8 padded to whole words. And the index after it. */
    private fun string(w: IntArray, at: Int): Pair<String, Int> {
        val n = w[at]
        val bytes = ByteArray(n) { k -> (w[at + 1 + k / 4] ushr (8 * (k % 4))).toByte() }
        return String(bytes, Charsets.UTF_8) to at + 1 + (n + 3) / 4
    }

    companion object {
        private const val TAG = "exact"
        /** The words of a field before its value, and of its look before its strings. */
        private const val HEAD = 13
        internal const val LOOK = 23
        private const val PLACED = 1
        private const val INERT = 2
        private const val DROP_OWN = 4
        /** The look's first word ([Native.fields]). */
        private const val MULTILINE = 1
        private const val PASSWORD = 2
        private const val DISABLED = 4
        private const val READONLY = 8
        private const val NO_CORRECT = 16
        private const val NO_SUGGEST = 32
        private const val ITALIC = 64
        private const val SUBMITS = 128
        private const val FOLLOWED = 256
        private const val RTL = 512
        private const val KEYBOARD_HINT = 1024
        private const val DECORATION_UNDERLINE = 2048
        private const val DECORATION_STRIKE = 4096
        private const val DECORATION_STYLE_SHIFT = 13
        private const val DECORATION_CURRENT_COLOR = 1 shl 16
        private const val FLOATED_LABEL = 1 shl 17
        private const val DECORATION_STRIKE_STYLE_SHIFT = 18
        private const val DECORATION_STRIKE_CURRENT_COLOR = 1 shl 21
        private const val UNDERLINE_OFFSET = 1 shl 22
        /** Its keyboard: a search's, and none at all. */
        private const val SEARCHES = 6
        private const val NO_KEYBOARD = 7
        /** What an action key does ([Native.fieldAction]). */
        private const val DONE = 2
        private const val GO = 3
        private const val NEXT = 4
        private const val PREVIOUS = 5
        private const val SEARCH = 6
        private const val SEND = 7
        private const val TAB = 16
        private const val BACKTAB = 17
        private const val NONE = 0
        private const val HOLDING = 1
        private const val OWNED = 2
        /** How far out of sight a field with no place is kept, px. */
        private const val AWAY = 100000f

        /** The activity that reads the host, whose theme a measuring field is made in ([detached]). */
        @Volatile internal var context: Context? = null
        /** The live hosted fields container for synchronous `rangeFrame` snapshots. */
        @Volatile internal var active: Fields? = null
        private val measurer = ThreadLocal<EditText>()

        /** [context]'s theme over the application context. The measuring field is kept as long as exact2's thread,
         * which outlives every activity (LLP 1115.001 D15.1), so it must not hold the activity it was made for. */
        private fun detached(context: Context): Context {
            val theme = (context as? Activity)?.let {
                runCatching { it.packageManager.getActivityInfo(it.componentName, 0).themeResource }.getOrNull()
            } ?: context.applicationInfo.theme
            return ContextThemeWrapper(context.applicationContext, theme)
        }
        private val faces = ConcurrentHashMap<String, Typeface>()

        /** An [EditText] with nothing of its style's that would move its text: no background and so no padding, no
         * minimum size, and no font padding, so that a line is as tall as its font says (Compose's text has none
         * either). What is left to measure is the text. */
        private fun <T : EditText> bare(v: T): T {
            v.background = null
            v.setPadding(0, 0, 0, 0)
            v.includeFontPadding = false
            v.minHeight = 0; v.minWidth = 0; v.minimumHeight = 0; v.minimumWidth = 0
            return v
        }

        /** The type a field is set in ([Native.fields]): size in px, weight, slant, tracking in ems, the line's
         * height in px (0: the font's own), the face's file with its index in a collection (`path#index`; empty:
         * the device's default family) and its axes as CSS writes `font-variation-settings` (empty: the weight's
         * alone). The default family's typeface takes no axes, so a field that moves one names the file text is drawn
         * from instead. Features combine the numeric and ligature variants with explicit settings, which win for
         * the same tag; empty restores the font's defaults. */
        private fun face(v: EditText, size: Float, weight: Int, italic: Boolean, spacing: Float, line: Float, family: String, axes: String, features: String) {
            v.setTextSize(TypedValue.COMPLEX_UNIT_PX, size)
            v.typeface = faces.getOrPut("$family|$weight|$italic|$axes") {
                val w = weight.coerceIn(1, 1000)
                val hash = family.lastIndexOf('#')
                val made = if (hash <= 0) null else try {
                    val builder = Typeface.Builder(File(family.substring(0, hash)))
                        .setTtcIndex(family.substring(hash + 1).toIntOrNull() ?: 0)
                    try { builder.setFontVariationSettings(axes.ifEmpty { "'wght' $w" }) } catch (e: RuntimeException) {}
                    builder.setWeight(w).setItalic(italic).build()
                } catch (e: RuntimeException) { null }
                made ?: Typeface.create(Typeface.DEFAULT, w, italic)
            }
            val feat = features.ifEmpty { null }
            if (v.fontFeatureSettings != feat) v.fontFeatureSettings = feat
            v.letterSpacing = spacing
            if (line > 0f) v.setLineHeight(max(1, line.roundToInt()))
            else if (v.lineSpacingExtra != 0f || v.lineSpacingMultiplier != 1f) v.setLineSpacing(0f, 1f)
        }

        /** The input type a field's `type`, `inputmode`, `autocapitalize`, `autocorrect` and `spellcheck` ask for. */
        private fun inputType(what: Int, keyboard: Int, capitalize: Int): Int {
            val password = what and PASSWORD != 0
            var t = when (keyboard) {
                1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
                2 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
                3 -> InputType.TYPE_CLASS_PHONE
                4 -> InputType.TYPE_CLASS_NUMBER
                5 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL or InputType.TYPE_NUMBER_FLAG_SIGNED
                else -> InputType.TYPE_CLASS_TEXT
            }
            if (password) t = if (t and InputType.TYPE_MASK_CLASS == InputType.TYPE_CLASS_NUMBER)
                InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD
            else InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            if (t and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return t
            if (what and MULTILINE != 0) t = t or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            if (password) return t
            t = t or when (capitalize) {
                1 -> InputType.TYPE_TEXT_FLAG_CAP_SENTENCES; 2 -> InputType.TYPE_TEXT_FLAG_CAP_WORDS
                3 -> InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS; else -> 0
            }
            // Android has one switch for the spell checker and the suggestions; autocorrect is a flag of its own, on
            // for prose as Compose's fields have it.
            if (what and NO_SUGGEST != 0) t = t or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            else if (what and NO_CORRECT == 0 && t and InputType.TYPE_MASK_VARIATION == 0) t = t or InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
            return t
        }

        /** Autofill's hints for HTML's `autocomplete`: its last token but `webauthn` (HTML's passkey marker, which
         * names no field: `username webauthn` is a username), as the platform names it. */
        private fun hints(autocomplete: String): Array<String> {
            val hint = when (autocomplete.trim().removeSuffix("webauthn").trim().substringAfterLast(' ')) {
                "email" -> View.AUTOFILL_HINT_EMAIL_ADDRESS; "username" -> View.AUTOFILL_HINT_USERNAME
                "current-password" -> View.AUTOFILL_HINT_PASSWORD; "new-password" -> "newPassword"
                "one-time-code" -> "smsOTPCode"; "name" -> View.AUTOFILL_HINT_NAME
                "given-name" -> "personGivenName"; "family-name" -> "personFamilyName"
                "tel" -> View.AUTOFILL_HINT_PHONE; "postal-code" -> View.AUTOFILL_HINT_POSTAL_CODE
                "street-address" -> View.AUTOFILL_HINT_POSTAL_ADDRESS; "country", "country-name" -> "addressCountry"
                "address-level1" -> "addressRegion"; "address-level2" -> "addressLocality"
                "cc-number" -> View.AUTOFILL_HINT_CREDIT_CARD_NUMBER; "cc-exp" -> View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE
                "cc-csc" -> View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE
                else -> return emptyArray()
            }
            return arrayOf(hint)
        }

        /**
         * A field's text, measured by the class that draws it (LLP 1115.001 D8): exact2 calls this while it lays the
         * page out, on the thread layout runs on, and has the answer when it returns. An [EditText] of this thread's
         * own, never attached, is set as the field is ([bare], [face]) and measured: its width, its height and its
         * first baseline in px, 21 bits each, or -1 when there is no reader to measure in. [flags]: bit 0 italic, bit
         * 1 a textarea, whose lines wrap at [width] px (negative: as long as they are).
         */
        @JvmStatic fun measure(size: Float, weight: Int, flags: Int, spacing: Float, line: Float, family: String, axes: String, features: String, text: String, width: Float): Long {
            val context = context ?: return -1L
            // A host booting on a thread of exact2's own: a view wants a looper to be made on.
            if (Looper.myLooper() == null) Looper.prepare()
            val v = measurer.get() ?: bare(EditText(unadjusted(detached(context)))).also {
                it.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
                // Never attached, so no parent gives it these; once it has a layout, setText reads them
                // (TextView.checkForResize) and would throw without them.
                it.layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
                measurer.set(it)
            }
            val multiline = flags and 2 != 0
            val type = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
                (if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0)
            if (v.inputType != type) v.inputType = type
            face(v, size, weight, flags and 1 != 0, spacing, line, family, axes, features)
            v.setText(text)
            val free = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
            val wide = if (multiline && width >= 0f) MeasureSpec.makeMeasureSpec(ceil(width).toInt(), MeasureSpec.EXACTLY) else free
            v.measure(wide, free)
            val most = (1 shl 21) - 1
            return min(v.measuredWidth, most).toLong() or (min(v.measuredHeight, most).toLong() shl 21) or
                (v.baseline.coerceIn(0, most).toLong() shl 42)
        }

        /**
         * `rangeFrame(id, start, end)` (LLP 1114.007 D7) for Android-hosted fields, called
         * synchronously from exact2's thread via JNI (`host/painted/src/canvas/field.rs`).
         * Writes `[x, y, width, height]` in physical pixels into [out].
         */
        @JvmStatic fun rangeFrame(id: Int, generation: Int, start: Int, end: Int, out: FloatArray): Boolean =
            active?.rangeFrame(id, generation, start, end, out) == true
    }
}

/** [context] with no font weight adjustment, for a field's [EditText]: Bold Text's step is in the weight the kernel
 * gives it (LLP 1115.000 D12.3, UIKit's step, which light weights take too), and a `TextView` would otherwise add the
 * device's adjustment to every typeface it is set in, the one it measures in included. */
/** An `EditText`'s selection as exact2 reads it, start then end: Android gives a selection made backward (Shift+Left)
 * its anchor first, and -1 where there is none. */
internal fun ordered(anchor: Int, edge: Int): Pair<Int, Int> = max(0, min(anchor, edge)) to max(0, max(anchor, edge))

internal fun unadjusted(context: Context): Context = ContextThemeWrapper(context, context.theme).apply {
    if (android.os.Build.VERSION.SDK_INT >= 31) applyOverrideConfiguration(Configuration().apply { fontWeightAdjustment = 0 })
}
