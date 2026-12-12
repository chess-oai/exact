package dev.exact.canvas

import android.content.Context
import android.graphics.RectF
import android.graphics.RenderNode
import android.os.SystemClock
import android.view.Choreographer
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.ViewGroupOverlay
import android.widget.EdgeEffect
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.math.sign

/** Where exact2's word for a pair goes ([Scrolling.onPaired]), with the sample it came after (one batched into the
 * call that sent it, [MotionEvent.getHistoricalX], or -1 for the call's own point) and the last publication made
 * before it was read ([Owner.pairTo]), or null for a word read at once. */
internal typealias Paired = (Int, IntArray, Long?) -> Unit

/**
 * A finger scrolls (LLP 1115.001 D7.1 to D7.3). The gesture and its physics are the reader's, with the platform's own
 * classes and nothing imitated: the system's touch slop and fling velocities ([ViewConfiguration]), [VelocityTracker],
 * [OverScroller] for the fling, the stretch [EdgeEffect] at the ends, and the scrollbar a [View] draws and fades.
 *
 * The reader moves a scroller at once and exact2 catches up: a scroller whose rows the stream keeps in a node of their
 * own (a group) is translated here, on the UI thread, in the frame the finger moved; exact2 is told how far
 * ([Native.scrolled]) and fills in rows behind it. A scroller with no such node (one inside another's row, one that
 * scrolls sideways, the page itself) moves when exact2's paint of it arrives, which the frame waits a moment for.
 *
 * What crosses to exact2 and back is `host/painted/src/presenter/scrollers.rs`:
 * - at down [Native.under] gives the scrollers, innermost first, and Exact's claimed physical scroll directions;
 * - at the slop crossing the direction picks the owner. A scroll cancels Exact's touch. If the direction is
 *   permitted but has no scroller, the page keeps hearing moves and the perpendicular axis can still cross;
 * - a move goes to the innermost scroller first and what it cannot take (it is at its end) to the next one out, as
 *   nested scrolling hands off on Android; what none can take stretches the innermost one's edge;
 * - with each stream exact2 says where the scrollers the reader knows are, where their rows were painted and how far
 *   they go ([Native.scrollers]), with a revision that moves on when the app scrolled one itself: the reader then
 *   takes exact2's offset and ends the fling that was moving it. A scroller that statement leaves out is gone.
 */
internal class Scrolling(private val view: ExactView) {
    /** One scroller as exact2 told it. */
    class Scroller(val id: Int) {
        /** Bit 0: it scrolls sideways; bit 1: up and down; bit 2: its rows are a node the reader moves; bit 3: no indicator;
         * bit 4: it hears `refresh`; bit 5: its `refreshing` is true; bits 6 and 7: what a drag of it does to the
         * keyboard ([dismiss]). */
        var flags = 0
            set(value) {
                field = value
                if (barless) clearBar()
            }
        /** What exact2 calls its revision: a move sent under an older one is dropped there. */
        var rev = 0
        /** Whether a statement has said where it is. */
        var told = false
        /** Logical offsets for drag travel, in pixels. */
        var nowX = 0f; var nowY = 0f; var minX = 0f; var minY = 0f; var maxX = 0f; var maxY = 0f
        /** Current, least and farthest logical offsets, in points. */
        var pointsX = 0f; var pointsY = 0f; var minPointsX = 0f; var minPointsY = 0f; var maxPointsX = 0f; var maxPointsY = 0f
        /** The offset of the recording, in device pixels. */
        var drawnX = 0f; var drawnY = 0f
        /** How far past its offset its content is painted under a claim (LLP 1123 D14), in points; 0 unclaimed. */
        var claimX = 0f; var claimY = 0f
        /** What the reader moved it by that no stream it has taken includes yet, in [pxScale] pixels. */
        var pendX = 0f; var pendY = 0f
        /** The window density ([ExactView.deviceScale]) that [nowX]..[maxY] and [pendX]/[pendY] are scaled to. */
        var pxScale = 0f
        /** The publication [port] was last taken from (`Owner`), 0 on the inline path, and whether a reply read after
         * it gave the port ([link]): such a reply outranks that publication's claim record ([told]). */
        var portPublication = 0L
        var portReplied = false
        /** The reader has moved it: its rows are placed here, not by exact2's moves. */
        var own = false
        /** The box it shows in, and its transformed local port when turned, scaled or sheared. */
        val port = RectF()
        var portTransform: PortTransform? = null
        /** What the view draws for its rows once an edge has stretched: see [record]. */
        var holder: RenderNode? = null
        /** Its edges' effects: top, bottom, left, right. */
        val edges = arrayOfNulls<EdgeEffect>(4)
        var bar: ScrollIndicator? = null
        var barH: ScrollIndicator? = null
        var overlay: ViewGroupOverlay? = null

        fun clearBar() {
            bar?.let { overlay?.remove(it); bar = null }
            barH?.let { overlay?.remove(it); barH = null }
        }

        fun clearPull() {
            val old = pull ?: return
            pull = null
            overlay?.remove(old)
        }
        /** Its snap, as the last touch's answer told it ([Native.under]): whether a rest must be a snap position, and
         * sideways ([0]) and up and down ([1]) the snapport's length (0: it does not snap that way), each snap area's
         * least and greatest offsets, and whether a snap may not pass over it (`scroll-snap-stop: always`). */
        var snapMandatory = false
        val snapPort = FloatArray(2)
        val snaps = arrayOf(FloatArray(0), FloatArray(0))
        val stops = arrayOf(BooleanArray(0), BooleanArray(0))
        /** It is a virtualized list: its areas past those told are asked for at a release ([Native.snapsAround]). */
        var snapList = false
        val barless get() = flags and 8 != 0
        val node get() = flags and 4 != 0
        val refreshes get() = flags and 16 != 0
        val refreshing get() = flags and 32 != 0
        /** Its pull to refresh, while that shows ([Refresh]). */
        var pull: Refresh? = null
        /** Its `refreshing` was seen true since its pull sent `refresh`. */
        var seen = false
        /** Its `keyboardDismissMode`: 0 nothing, [Dismissal.ON_DRAG] or [Dismissal.INTERACTIVE]. */
        val dismiss get() = (flags shr 6) and 3
        val dismissPadding get() = ((flags ushr 16) and 0x7FFF) * 0.25f
        fun at(sideways: Boolean) = if (sideways) nowX + pendX else nowY + pendY
        fun start(sideways: Boolean) = if (sideways) minX else minY
        fun end(sideways: Boolean) = if (sideways) maxX else maxY
    }

    /** A scroller under the touch, the axes it takes part on for a drag from there, whether it zooms and whether a
     * double tap there zooms it ([Zooming]). */
    private class Link(val s: Scroller, val x: Boolean, val y: Boolean, val zoom: Boolean = false, val taps: Boolean = false, val startY: Float = s.at(false))
    /** A move sent to exact2's thread: its number, scroller, delta in pixels, and the window scale it was sent at. */
    private class Sent(val seq: Int, val s: Scroller, val dx: Float, val dy: Float, val scale: Float) {
        init { require(scale.isFinite() && scale > 0f) { "sent scroll at scale $scale" } }
    }

    private val scrollers = HashMap<Int, Scroller>()
    private val sent = ArrayDeque<Sent>()
    /** Device pixels a point in the stream the last statement describes, which its rows' pixels are in. */
    private var scale = 1f
    private val config = ViewConfiguration.get(view.context)
    private val slop = config.scaledTouchSlop
    private val minFling = config.scaledMinimumFlingVelocity
    private val maxFling = config.scaledMaximumFlingVelocity
    private val frames = Choreographer.getInstance()
    private val edges = ScrollEdges(view, frames, scrollers)
    /** Its settle onto a snap position ([OverScroller.startScroll]) eases out as ViewPager's does. */
    private val fling = OverScroller(view.context) { t -> val u = t - 1f; u * u * u * u * u + 1f }
    private val dismissal = Dismissal(view)
    /** The scroller a pull to refresh is pulling, and how far the finger has pulled it, px. */
    private var pulling: Scroller? = null
    private var pulled = 0f
    private var tracker: VelocityTracker? = null

    /** The touch that is down: counted, so an answer for one that ended is not taken for the next. */
    var serial = 0
        private set
    private var mode = IDLE
        set(value) {
            // A fling that ends, however it ends (at rest, caught by a finger, stopped by the app), is told.
            if (field == FLINGING && value != FLINGING) { rested(); sharedFling = false }
            field = value
        }
    val timerActive: Boolean get() = mode != IDLE || zooming.active
    val dragging: Boolean get() = mode == DRAGGING
    /** A touch just caught a fling, and nothing exact2 could answer for it changes how its drag moves or is let go:
     * no scroller of it zooms, snaps, or sits in a sheet. */
    val drags: Boolean get() = mode == DRAGGING && !policy.hasNestedSheet && chain.none { it.zoom } &&
        active.none { it.snapPort[0] > 0f || it.snapPort[1] > 0f }
    private var chain: List<Link> = emptyList()
    private var policy = TouchPolicy.NONE
    /** A second finger may pair with the first on a transform (`transformDragFor`), [TouchPolicy.PINCHES]. exact2
     * alone decides what the pair is, and the reader waits on its word ([paired]). */
    private var pinches = false
    /** What came of the touch from its second finger on while the reader waits on that word. */
    private var awaiting: ArrayList<MotionEvent>? = null
    /** A touch that ended while the reader waited on the word for its pair, as it was then, while a later one began:
     * taken when the word comes ([paired]). */
    private class Late(val serial: Int, val held: ArrayList<MotionEvent>, val chain: List<Link>, val policy: TouchPolicy,
        val sheet: Sheet?, val mode: Int, val tracker: VelocityTracker?, val at: FloatArray, val fingers: IntArray,
        val openAxes: Int, val sameOrigin: Boolean)
    private var late: Late? = null
    /** A replay takes many moves at once: a scroller with no node of its own waits for exact2's paint once, after
     * them ([awaitScrolled]). */
    private var catchingUp = false
    private var owesPaint = false
    /** The touch's first finger, which exact2 hears as the touch itself ([Fingers]). */
    private var primary = -1
    /** A drag a pair gave the scroll follows the midpoint of [pointer] and this finger until either lifts; else -1. */
    private var partner = -1
    private class Sheet(val id: Int, val generation: Int, var top: Float, val highest: Float, val lowest: Float) {
        var moved = false
    }
    private var sheet: Sheet? = null

    private var answered = false
    /** The drag's or the fling's axis, and the scrollers it moves, innermost first. */
    private var sideways = false
    private var active: List<Scroller> = emptyList()
    private var pointer = -1
    private var tool = 0
    /** Whether [downX]/[downY] still match [Contacts]'s down origin for [primary]. */
    private var sameOrigin = true
    internal var openAxes = TouchPolicy.ALL
        private set
    internal var engineCrossing: Crossing? = null
        private set
    private var downX = 0f
    private var downY = 0f
    private var lastX = 0f
    private var lastY = 0f
    private var flingAt = 0
    /** Where the drag's innermost scroller was when the drag began, along its axis ([snapRest]'s start). */
    private var dragFrom = 0f
    private var sharedFling = false
    var caughtSharedFling = false
        private set
    private var liftSerial = -1
    private var liftX = 0f
    private var liftY = 0f
    /** What came of the touch that is down before exact2's answer for it ([touch]), and its down. */
    private val early = ArrayList<MotionEvent>()
    private var down: MotionEvent? = null
    /** A touch that ended before exact2's answer for it came, while a later one began: its serial, its down and what
     * followed. Answers come in the order the downs were asked about, so these are taken in order ([owed]). */
    private class Owed(val serial: Int, val events: List<MotionEvent>)
    private val owing = ArrayDeque<Owed>()
    /** An earlier touch is being taken now ([owed]): exact2 heard all of it already, so nothing is cancelled there. */
    private var replaying = false
    /** The scrollers the drag has moved, each told to exact2 as dragged from its first move ([move]) and held so
     * until the lift, or until the fling the lift threw stops ([lifted], [rested]). */
    private val held = LinkedHashSet<Scroller>()
    /** A zoomable scroller's pinch, double tap and pan (LLP 1057.001.000 §5). */
    private val zooming = Zooming(view, object : Zooming.Host {
        override fun pan(s: Scroller, dx: Float, dy: Float) = panBoth(s, dx, dy)
        override fun rescale(s: Scroller) = rescale(s, view.deviceScale)
        override fun tell(f: () -> Unit) = this@Scrolling.tell(f)
        override fun took(x: Float, y: Float, tool: Int, begin: (() -> Unit)?) {
            val dragging = mode == DRAGGING
            if (dragging) {
                settleSheet(0f)
                dismissal.lifted(0f)
                pulling?.let { pulled(it, false) }
                edged()?.edges?.forEach { it?.onRelease() }
                begin?.let(::tell)
                lifted(0f, false)
            }
            if (mode != FLINGING) mode = IDLE
            if (!replaying) view.cancelContact(x, y, tool)
            if (!dragging) begin?.let(::tell)
        }
    })

    /** The scroller that first moved in the last [move], and whether this drag has said what it does to the keyboard. */
    private var mover: Scroller? = null
    private var keyed = false

    /**
     * A touch event: whether it was taken here (a scroll's), so that exact2 does not hear it. A down, and every move
     * until the touch is known to be a scroll, goes on to exact2: it may be a tap, a press, or a gesture of its own.
     * [beforeCrossing] forwards the prefix of a batch before interception or a later Exact claim replaces its mark.
     *
     * Nothing of a touch is decided before exact2's answer for its down ([under]) says what is under it. What comes
     * before the answer is kept ([early]) and taken when it comes, event by event and in order, as it would have been
     * had the answer come at once ([next], [caughtUp]): a frame that answers late loses none of the finger's way, its
     * turns at a scroller's end, a finger that lifted, or the lift itself.
     */
    fun touch(e: MotionEvent, disallowIntercept: Boolean = false, heard: Boolean = false, crossing: Crossing? = null,
        decided: Boolean = false, keptByChild: ((Crossing) -> Boolean)? = null,
        beforeCrossing: ((Int) -> Unit)? = null): Boolean {
        engineCrossing = null
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            awaiting?.takeIf { it.last().actionMasked.let { a -> a == MotionEvent.ACTION_UP || a == MotionEvent.ACTION_CANCEL } }?.let { held ->
                unlate()
                late = Late(serial, held, chain, policy, sheet, mode, tracker, floatArrayOf(downX, downY, lastX, lastY), intArrayOf(pointer, primary, partner, tool), openAxes, sameOrigin)
                awaiting = null; tracker = null; sheet = null
            }
            settleSheet(0f)
            dismissal.lifted(0f)
            // A down that replaces one never lifted ends its drag.
            if (mode == DRAGGING) lifted(0f, false)
            caughtSharedFling = false
            val ended = early.any { it.actionMasked == MotionEvent.ACTION_UP || it.actionMasked == MotionEvent.ACTION_CANCEL }
            val first = down
            if (mode == WATCHING && !answered && ended && first != null) {
                // The touch before this one is over and still waits for its answer: it is taken when that comes.
                owing.addLast(Owed(serial, listOf(first) + early))
                early.clear(); down = null
            } else forget()
            down = MotionEvent.obtain(e)
            tracker?.recycle()
            tracker = VelocityTracker.obtain().also { it.addMovement(e) }
            pointer = e.getPointerId(0); tool = e.tool(0); primary = pointer; partner = -1
            downX = e.x; downY = e.y; lastX = e.x; lastY = e.y; sameOrigin = true; openAxes = TouchPolicy.ALL
            unpair()
            serial++
            if (zooming.catches(e.x, e.y)) {
                // A finger on a zoomed scroller that is flinging stops it and pans it.
                mode = WATCHING; answered = false; chain = emptyList(); policy = TouchPolicy.NONE
                return true
            }
            if (mode == FLINGING) {
                // A finger on a list that is flinging stops it and has it, as the platform's lists do: no press.
                halt()
                // The drag that catches it begins where it was caught ([snapRest]'s start).
                // A new contact on a shared list can lower its sheet after reaching the start.
                val caught = active.any { it.port.contains(e.x, e.y) }
                caughtSharedFling = caught && sharedFling
                if (caught && !sharedFling) {
                    mode = DRAGGING
                    dragFrom = active.first().let { rescale(it, view.deviceScale); it.at(sideways) }
                    keyed = false
                    return true
                }
            }
            mode = WATCHING; answered = false; chain = emptyList(); policy = TouchPolicy.NONE
            return false
        }
        if (mode == WATCHING && !answered) { early.add(MotionEvent.obtain(e)); return false }
        return take(e, disallowIntercept, heard, crossing, decided, keptByChild, beforeCrossing)
    }

    private fun take(e: MotionEvent, disallowIntercept: Boolean = false, heard: Boolean = false, crossing: Crossing? = null,
        decided: Boolean = false, keptByChild: ((Crossing) -> Boolean)? = null,
        beforeCrossing: ((Int) -> Unit)? = null): Boolean {
        // Held for exact2's word, and not taken: exact2 hears all of it meanwhile, its end included.
        engineCrossing = if (mode == IDLE || awaiting != null) crossing else null
        awaiting?.let { held -> held.add(MotionEvent.obtain(e)); return false }
        val i = if (e.actionMasked == MotionEvent.ACTION_MOVE) e.findPointerIndex(pointer) else -1
        val first = if (mode != WATCHING || disallowIntercept || i < 0) null
            else if (decided && sameOrigin && pointer == primary) crossing else crossingOf(e, i)
        val freePan = mode == WATCHING && first == null && !policy.anyClaim && openAxes == TouchPolicy.ALL &&
            chain.firstOrNull()?.let { it.zoom && it.x && it.y } == true && !view.fieldKeeps()
        if (zooming.touch(e, disallowIntercept, freePan, beforeCrossing)) {
            if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) {
                if (mode != FLINGING) mode = IDLE
                tracker?.recycle(); tracker = null
            }
            return true
        }
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                tracker?.addMovement(e)
                if (i < 0) return mode == DRAGGING
                if (first != null) decide(e, i, first, keptByChild, beforeCrossing)
                if (zooming.owns) return true
                if (mode != DRAGGING) return false
                follow(e, e.historySize)
                return true
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if ((mode == WATCHING || mode == THEIRS) && pinches && heard) { awaiting = arrayListOf(MotionEvent.obtain(e)); return false }
                if (mode != DRAGGING) return false
                // A pair's drag follows its midpoint still. Otherwise another finger takes the drag, as ScrollView's does.
                if (partner >= 0) return true
                val i = e.actionIndex
                pointer = e.getPointerId(i); partner = -1; lastX = e.getX(i); lastY = e.getY(i)
                return true
            }
            MotionEvent.ACTION_POINTER_UP -> {
                val i = e.actionIndex
                val id = e.getPointerId(i)
                if (id == partner) {
                    partner = -1
                    val p = e.findPointerIndex(pointer)
                    lastX = e.getX(p); lastY = e.getY(p)
                } else if (id == pointer) {
                    // The finger followed lifts and one still down is followed, as ScrollView's onSecondaryPointerUp
                    // has it: the pair's other, else another. Not yet a scroll, the slop is measured from where that
                    // finger is now.
                    val other = if (partner >= 0) e.findPointerIndex(partner) else if (i == 0) 1 else 0
                    partner = -1
                    pointer = e.getPointerId(other); lastX = e.getX(other); lastY = e.getY(other)
                    if (mode == WATCHING) { downX = lastX; downY = lastY; sameOrigin = false; openAxes = TouchPolicy.ALL }
                    tracker?.clear()
                }
                return mode == DRAGGING
            }
            else -> {
                val lifted = e.actionMasked == MotionEvent.ACTION_UP
                if (lifted) tracker?.addMovement(e)
                val was = mode
                if (lifted && was == WATCHING) engineCrossing = crossing?.takeIf { it.dx.isFinite() && it.dy.isFinite() }?.let {
                    val idx = e.findPointerIndex(pointer)
                    if (disallowIntercept || view.fieldKeeps()) it else policy.decideLift(it, openAxes, slop.toFloat(),
                        chain.any { l -> l.x }, chain.any { l -> l.y }, sheet != null) { s, a -> if (idx >= 0) crossingOf(e, idx, s, a) else null }
                }
                if (was == THEIRS && lifted) tracker?.let {
                    it.computeCurrentVelocity(1000, maxFling.toFloat())
                    liftSerial = serial
                    liftX = -it.getXVelocity(pointer)
                    liftY = -it.getYVelocity(pointer)
                }
                val catchOnly = caughtSharedFling && was == WATCHING && lifted
                if (catchOnly) view.cancelContact(e.x, e.y, tool)
                if (was == DRAGGING) release(lifted) else mode = IDLE
                tracker?.recycle(); tracker = null
                return was == DRAGGING || catchOnly
            }
        }
    }

    /** An accepted down can stop a fling, but scroll interception still waits for the new contact's slop. */
    fun hosted() { if (mode == DRAGGING) mode = WATCHING }

    /** This sequence no longer belongs to scrolling; unrelated refreshes and edge effects stay visible. */
    fun yieldToHosted() {
        settleSheet(0f)
        dismissal.lifted(0f)
        if (mode == DRAGGING) lifted(0f, false)
        caughtSharedFling = false
        zooming.stopped()
        if (mode == WATCHING || mode == DRAGGING) mode = IDLE
        unpair(); unlate()
        forget()
        for (o in owing) for (e in o.events) e.recycle()
        owing.clear()
        tracker?.recycle(); tracker = null
        serial++
    }

    /**
     * The next event of the touch that came before exact2's answer for it ([early]), taken now that the answer has
     * come: whether the scroll has the touch from it on. A touch a hosted field held for itself is let go of one event
     * at a time through this ([Fields.under]), each taken here before the field has it, as a live one is: once the
     * scroll has it, the field had the touch only up to there and is cancelled. False for an answer that is not
     * touch [serial]'s.
     */
    fun next(serial: Int): Boolean {
        if (serial != this.serial || !answered) return false
        val e = early.removeFirstOrNull() ?: return mode == DRAGGING
        try { return take(e) } finally { e.recycle() }
    }

    /** exact2's answer for touch [serial] was given, and anything that held the touch for it has had it: what is
     * left of what came before it is taken, in order. */
    fun caughtUp(serial: Int) {
        if (serial != this.serial || !answered) return
        while (early.isNotEmpty()) next(serial)
    }

    /**
     * The answer [w] for touch [o], which ended before it came while a later touch began: [o] is taken now, from its
     * down to its end, as it would have been had its answer come at once, and a fling it threw stops where the later
     * touch came down. The later touch, which has done nothing yet but wait for its own answer, is set aside meanwhile.
     */
    private fun owed(o: Owed, w: IntArray) {
        try {
            aside {
                val first = o.events[0]
                tracker = VelocityTracker.obtain().also { it.addMovement(first) }
                pointer = first.getPointerId(0); tool = first.tool(0); primary = pointer; partner = -1
                downX = first.x; downY = first.y; lastX = first.x; lastY = first.y
                mode = WATCHING; openAxes = TouchPolicy.ALL; sameOrigin = true
                if (w.size >= 3) {
                    answered(w)
                    for (e in o.events.drop(1)) take(e)
                }
            }
        } finally { for (e in o.events) e.recycle() }
    }

    /** [f] takes an earlier touch while the later one, which has done nothing yet but wait for its own answer, is set
     * aside, and is as it was after. A fling the earlier one threw stops where the later came down. */
    private fun aside(f: () -> Unit) {
        val held = ArrayList(early); early.clear()
        val heldDown = down; down = null
        val heldTracker = tracker; tracker = null
        val at = floatArrayOf(downX, downY, lastX, lastY)
        val heldPointer = pointer; val heldTool = tool; val heldMode = mode; val heldPrimary = primary
        val heldChain = chain; val heldPolicy = policy; val heldSheet = sheet; val heldLift = liftSerial
        val axes = openAxes; val origin = sameOrigin
        replaying = true
        try {
            f()
            if (mode == FLINGING) { halt(); mode = IDLE }
        } finally {
            replaying = false
            tracker?.recycle()
            tracker = heldTracker; early.addAll(held); down = heldDown
            downX = at[0]; downY = at[1]; lastX = at[2]; lastY = at[3]
            pointer = heldPointer; tool = heldTool; primary = heldPrimary; partner = -1
            mode = heldMode; answered = false; chain = heldChain; policy = heldPolicy; sheet = heldSheet; liftSerial = heldLift
            openAxes = axes; sameOrigin = origin
            unpair()
        }
    }

    /** What came of the touch before exact2's answer, let go of. */
    private fun forget() {
        for (e in early) e.recycle()
        early.clear()
        down?.recycle(); down = null
    }

    /**
     * The activity stopped, or the view left its window: a fling ends where it is, and a touch that is down, or
     * that exact2 has not answered for yet, is over with what came of it. An answer that comes after moves nothing,
     * so neither does a lift that came before it: nothing scrolls or flings in a window that is not shown.
     */
    fun stopped() {
        settleSheet(0f)
        // A pull to refresh goes, and stops turning ([Refresh.onDetachedFromWindow]).
        for (s in scrollers.values) { s.clearPull(); s.clearBar() }
        for (o in owing) for (e in o.events) e.recycle()
        owing.clear()
        if (mode == DRAGGING) lifted(0f, false)
        zooming.stopped()
        pulling?.let { pulled(it, false) }
        dismissal.lifted(0f)
        forget()
        tracker?.recycle(); tracker = null
        released()
        serial++
        mode = IDLE; answered = false; chain = emptyList(); policy = TouchPolicy.NONE; active = emptyList(); pointer = -1; primary = -1; partner = -1
        unpair(); unlate()
        halt()
        edges.stop()
    }

    /**
     * exact2's answer for touch [serial] ([Native.under]): the claims, a count, and eleven words a scroller. The
     * statement that tells each scroller's place is published before this arrives ([Owner.under]). It decides
     * nothing itself: what came of the touch meanwhile is taken after it ([next], [caughtUp]).
     */
    fun under(serial: Int, w: IntArray) {
        if (serial != this.serial) { owing.firstOrNull { it.serial == serial }?.let { owing.remove(it); owed(it, w) }; return }
        if ((mode != WATCHING && mode != DRAGGING) || w.size < 3) return
        answered(w)
    }

    /** The claims and the scrollers of exact2's answer [w], for the touch being taken. */
    private fun answered(w: IntArray) {
        val p = TouchPolicy.decode(w[0])
        policy = p
        val links = ArrayList<Link>(w[1])
        // After the claims and the count, the hosted field under the touch ([Fields.under]); then the scrollers.
        var i = 3
        // The words after the scrollers are the module button's ([Native.under]).
        val end = minOf(w.size, 3 + 11 * w[1])
        while (i + 11 <= end) {
            links.add(link(w, i))
            i += 11
        }
        // After the module's thirteen words, each scroller's snap.
        sheet = if (p.hasNestedSheet && end + 5 <= w.size)
            Sheet(w[end], w[end + 1], f(w[end + 2]), f(w[end + 3]), f(w[end + 4])) else null
        pinches = p.pinches
        var at = end + (if (sheet != null) 5 else 0) + 13
        for (link in links) {
            if (at >= w.size) break
            val s = link.s
            s.snapMandatory = w[at] and 4 != 0
            s.snapList = w[at] and 8 != 0
            at++
            for (axis in 0..1) {
                if (at + 2 > w.size) break
                val n = w[at + 1]
                s.snapPort[axis] = f(w[at])
                s.snaps[axis] = FloatArray(2 * n) { f(w[at + 2 + 3 * (it / 2) + it % 2]) }
                s.stops[axis] = BooleanArray(n) { w[at + 4 + 3 * it] != 0 }
                at += 2 + 3 * n
            }
        }
        // The indicators of scrollers this touch is not over go: they have faded, or are about to.
        for (s in scrollers.values) if (links.none { it.s === s }) s.clearBar()
        chain = links
        answered = true
        // The innermost zoomable scroller under the down has its own gestures; a drag of it is its pan while it is
        // the innermost scroller there and can move.
        val d = down
        if (d != null && !replaying) {
            val z = links.firstOrNull { it.zoom }
            // A full-axis claim leaves the other axis to the ordinary drag chain for nested handoff.
            val freeAxes = p.claims and TouchPolicy.X != TouchPolicy.X && p.claims and TouchPolicy.Y != TouchPolicy.Y &&
                !p.sheet && !(p.sheetUp && p.sheetDown)
            val pans = z != null && links.first() === z && (z.x || z.y) && freeAxes
            zooming.down(d, z?.s, z?.taps == true, pans)
        }
    }

    /** The scroller whose eleven words of exact2's answer begin at [w]`[i]` ([Native.under]), as a link of the chain. */
    private fun link(w: IntArray, i: Int): Link {
        val s = scrollers.getOrPut(w[i]) { Scroller(w[i]) }
        val px = view.deviceScale
        if (!s.told) {
            s.rev = w[i + 2]; s.nowX = f(w[i + 3]); s.nowY = f(w[i + 4]); s.maxX = f(w[i + 5]); s.maxY = f(w[i + 6])
            s.pxScale = px
        } else {
            rescale(s, px)
        }
        // A queued hit reply can predate the latest statement.
        val policy = (if (s.told) s.flags else w[i + 1]) and SAID
        val axes = (if (s.told) s.flags else w[i + 1]) and 3
        s.flags = axes or policy
        // Keep the port a later publication gave when the reply was read before it; a reply read at once is the newest
        val read = replied[w]
        if (read == null || read >= s.portPublication) {
            s.port.set(f(w[i + 7]), f(w[i + 8]), f(w[i + 7]) + f(w[i + 9]), f(w[i + 8]) + f(w[i + 10]))
            if (read != null) { s.portPublication = read; s.portReplied = true }
        }
        return Link(s, w[i + 1] and 1 != 0, w[i + 1] and 2 != 0, w[i + 1] and ZOOM_FLAG != 0, w[i + 1] and DOUBLE_TAP_FLAG != 0)
    }

    /** What exact2, running on this thread, answered the touch or finger it was just told: a shared list's release
     * ([list]), and the word for a pair the reader waits on ([paired]), sample [h]'s, which is taken after this event,
     * as it is when exact2 has a thread of its own ([Owner]). */
    fun heard(list: IntArray?, paired: Paired?, h: Int = -1) {
        if (list != null) heightReleased(serial, list)
        paired?.let { done -> Native.paired()?.let { w -> view.post { done(h, w, null) } } }
    }

    /** While the reader waits on exact2's word for a pair, where the word that comes after a sample of the event just
     * held goes ([Paired]): [own] is that event's sample sent as the touch's or the finger's own point (one of its
     * [MotionEvent.getHistorySize] batched ones, or past them its current one). */
    fun onPaired(own: Int = Int.MAX_VALUE): Paired? {
        val held = awaiting ?: return null
        val touch = serial; val k = held.lastIndex
        return { h, w, at -> at?.let { replied(w, it) }; paired(touch, k, if (h < 0) own else h, w) }
    }

    /**
     * exact2's word [w] for the pair of touch [touch] ([Native.paired]), which came after sample [h] of event [k] held
     * meanwhile: what came of the touch is taken as it would have been had the word come at once. The transform's pair
     * is exact2's for the rest of the touch, and a scroll's drag begins at that sample ([scrollFrom]). Otherwise the
     * first finger goes on deciding alone, with what exact2 claimed if it keeps the touch.
     */
    private fun paired(touch: Int, k: Int, h: Int, w: IntArray) {
        if (touch != serial) {
            val l = late?.takeIf { it.serial == touch } ?: return
            late = null
            // The touch that came down since has done nothing yet but wait for its answer ([owed]).
            if (mode != WATCHING || answered) { l.held.forEach { it.recycle() }; l.tracker?.recycle(); return }
            aside {
                chain = l.chain; policy = l.policy; sheet = l.sheet; mode = l.mode; tracker = l.tracker
                downX = l.at[0]; downY = l.at[1]; lastX = l.at[2]; lastY = l.at[3]
                pointer = l.fingers[0]; primary = l.fingers[1]; partner = l.fingers[2]; tool = l.fingers[3]
                openAxes = l.openAxes; sameOrigin = l.sameOrigin
                resolve(l.held, k, h, w)
            }
            return
        }
        val held = awaiting ?: return
        awaiting = null; pinches = false
        resolve(held, k, h, w)
    }

    private fun resolve(held: List<MotionEvent>, k: Int, h: Int, w: IntArray) {
        catchingUp = true
        try {
            when (w.getOrElse(0) { 3 }) {
                1 -> { mode = THEIRS; for (e in held) take(e) }
                2 -> if (w.size >= 5) scrollFrom(held, k.coerceAtMost(held.lastIndex), h, w) else for (e in held) take(e)
                0 -> {
                    // exact2 let go of the touch: what it claimed is no one's.
                    policy = policy.withoutClaims()
                    if (mode == THEIRS) mode = WATCHING
                    for (e in held) take(e)
                }
                else -> for (e in held) take(e)
            }
        } finally {
            catchingUp = false
            for (e in held) e.recycle()
            if (owesPaint) { owesPaint = false; view.awaitScrolled() }
        }
    }

    /**
     * The pair's travel became a scroll's at sample [h] of [held]`[k]`, and [w] says how: the axis, the way the pair's
     * midpoint went along it, the pair's fingers then, and the scroller's words ([Native.paired]). The drag follows the
     * midpoint of the fingers still down, and takes the way past the slop as [begin] does.
     */
    private fun scrollFrom(held: List<MotionEvent>, k: Int, sample: Int, w: IntArray) {
        val e = held[k]
        val h = sample.coerceAtMost(e.historySize)
        for (n in 0..k) if (held[n].actionMasked == MotionEvent.ACTION_MOVE) tracker?.addMovement(held[n])
        // The scroller as it is now: it may have had nowhere to go at the touch's down, or only another way.
        if (w.size >= 16) link(w, 5).let { l ->
            val at = chain.indexOfFirst { it.s === l.s }
            chain = if (at < 0) listOf(l) + chain else chain.toMutableList().also { it[at] = l }
        }
        val fingers = intArrayOf(w[3], w[4]).map { if (it == -1) primary else it }.filter { it >= 0 && e.findPointerIndex(it) >= 0 }
        pointer = fingers.firstOrNull() ?: e.getPointerId(e.actionIndex)
        partner = fingers.getOrElse(1) { -1 }
        val sideways = w[1] == 0
        val travel = Float.fromBits(w[2])
        val x = followed(e, h, true); val y = followed(e, h, false)
        downX = if (sideways) x - travel else x
        downY = if (sideways) y else y - travel
        begin(sideways, x, y)
        follow(e, h)
        if (e.actionMasked != MotionEvent.ACTION_MOVE) take(e) else if (h < e.historySize) follow(e, e.historySize)
        for (n in k + 1 until held.size) take(held[n])
    }

    /** The drag follows its finger, or the midpoint of [pointer] and [partner], to sample [h] of [e] (its history, then
     * [MotionEvent.getHistorySize] for the event's own). */
    private fun follow(e: MotionEvent, h: Int) {
        val x = followed(e, h, true); val y = followed(e, h, false)
        val d = if (sideways) lastX - x else lastY - y
        lastX = x; lastY = y
        if (d != 0f) drag(d, x, y)
        dismissal.moved(y)
    }

    private fun followed(e: MotionEvent, h: Int, x: Boolean): Float {
        fun at(i: Int) = if (h < e.historySize) (if (x) e.getHistoricalX(i, h) else e.getHistoricalY(i, h)) else if (x) e.getX(i) else e.getY(i)
        val i = e.findPointerIndex(pointer)
        val j = if (partner >= 0) e.findPointerIndex(partner) else -1
        return if (j >= 0) (at(i) + at(j)) * 0.5f else at(i)
    }

    private fun unpair() {
        pinches = false
        awaiting?.let { for (e in it) e.recycle() }
        awaiting = null
    }

    private fun unlate() {
        late?.let { l -> l.held.forEach { it.recycle() }; l.tracker?.recycle() }
        late = null
    }

    private fun awaitScrolled() { if (catchingUp) owesPaint = true else view.awaitScrolled() }

    private fun crossingOf(e: MotionEvent, i: Int, start: Int = 0, axes: Int = openAxes): Crossing? {
        var from = start
        // A pointer handoff can name only one finite origin. Keep that axis's accumulated travel.
        while (from <= e.historySize && (!downX.isFinite() || !downY.isFinite())) {
            if (!downX.isFinite()) downX = e.sampleX(i, from)
            if (!downY.isFinite()) downY = e.sampleY(i, from)
            if (downX.isFinite() && downY.isFinite()) break
            from++
        }
        return Crossing.of(downX, downY, slop.toFloat(), e.historySize + 1,
            { e.sampleX(i, it) }, { e.sampleY(i, it) }, axes, from)
    }

    private fun decide(e: MotionEvent, i: Int, first: Crossing, keptByChild: ((Crossing) -> Boolean)?,
        beforeCrossing: ((Int) -> Unit)?) {
        if (view.fieldKeeps()) return
        val hasX = chain.any { it.x }; val hasY = chain.any { it.y }; val hasSheet = sheet != null
        val zoom = chain.firstOrNull()?.takeIf { it.zoom }
        var sample: Crossing? = first
        while (sample != null) {
            val h = sample.sampleIndex
            for (attempt in 0..1) {
                val c = sample.onAxes(openAxes, slop.toFloat()) ?: break
                if ((h != first.sampleIndex || c.sideways != first.sideways) && keptByChild?.invoke(c) == true) return
                when (policy.decideScroll(c, hasX, hasY, hasSheet)) {
                    TouchPolicy.DECIDE_THEIRS -> {
                        if (engineCrossing?.let { it.sampleIndex < h } == true) beforeCrossing?.invoke(h)
                        mode = THEIRS; engineCrossing = c; return
                    }
                    TouchPolicy.DECIDE_HORIZONTAL, TouchPolicy.DECIDE_VERTICAL -> {
                        beforeCrossing?.invoke(h)
                        if (h > 0 && keptByChild?.invoke(c) == true) return
                        val zoomAxis = zoom != null && if (c.sideways) zoom.x else zoom.y
                        if (zoomAxis && !policy.blocksScroll(c.directionMask(), false) &&
                            zooming.panAtCrossing(e, i, c)) return
                        begin(c.sideways, e.sampleX(i, h), e.sampleY(i, h)); return
                    }
                }
                if (c.directionMask() == 0 || !c.dx.isFinite() || !c.dy.isFinite()) break
                if (engineCrossing == null) engineCrossing = c.unowned()
                openAxes = openAxes and c.axis.inv()
            }
            sample = crossingOf(e, i, h + 1)
        }
    }

    /** The touch at ([x], [y]) is a scroll along [sideways]: exact2 is told to let go of it. */
    private fun begin(sideways: Boolean, x: Float, y: Float) {
        this.sideways = sideways
        active = chain.filter { if (sideways) it.x else it.y }.map { it.s }
        dragFrom = active.firstOrNull()?.let { rescale(it, view.deviceScale); it.at(sideways) } ?: 0f
        mode = DRAGGING
        // The drag takes the way the finger went past the slop, as RecyclerView's does: all of it when the move that
        // crossed the slop went far past it (a quick swipe, or moves held back until a late answer).
        lastX = if (sideways && abs(x - downX) > slop) downX + sign(x - downX) * slop else x
        lastY = if (!sideways && abs(y - downY) > slop) downY + sign(y - downY) * slop else y
        if (!replaying) view.cancelContact(x, y, tool)
        keyed = false
    }

    /** Upward travel raises the sheet first. Downward travel reaches it after the list returns to its start. */
    private fun moveSheet(delta: Float): Float {
        val s = sheet ?: return 0f
        val top = (s.top - delta).coerceIn(s.highest, s.lowest)
        val consumed = s.top - top
        if (consumed != 0f) {
            s.top = top; s.moved = true
            tell { Native.sheetDrag(s.id, s.generation, top, false, 0f) }
            view.tick()
        }
        return consumed
    }

    private fun settleSheet(velocity: Float): Boolean {
        val s = sheet ?: return false
        sheet = null
        if (!s.moved) return false
        // Below its highest detent the sheet takes a fling up. A fling down is the list's while it can still scroll
        // toward its start, as Material 3's sheet gives its content first use of one
        // (ConsumeSwipeWithinBottomSheetBoundsNestedScrollConnection), and a pull to refresh keeps its release.
        val listTakesRelease = pulling != null ||
            (if (velocity > 0f) s.top <= s.highest else active.any { rescale(it, view.deviceScale); it.at(false) > 0f })
        val fingerVelocity = if (listTakesRelease) 0f else -velocity
        tell { Native.sheetDrag(s.id, s.generation, s.top, true, fingerVelocity) }
        view.tick()
        return !listTakesRelease
    }

    /** The finger moved [delta] px along the drag's axis (toward the end positive), at ([x], [y]). */
    private fun drag(delta: Float, x: Float, y: Float) {
        var d = delta
        if (!sideways && d > 0f) d -= moveSheet(d)
        if (d == 0f) return
        // A pull to refresh, and a stretched edge, take the finger's way back before anything scrolls.
        pulling?.let { s ->
            if (d <= 0f) return@let
            val back = minOf(d, pulled); pulled -= back; d -= back; s.pull?.pull(pulled)
            // Taken all the way back and on: the pull is over, and the drag scrolls, and flings, as any other.
            if (pulled <= 0f && d > 0f) { pulling = null; unpull(s) }
        }
        val edged = edged()
        if (edged != null) d -= edges.relax(edged, sideways, d, x, y)
        mover = null
        var rest = if (d != 0f) move(d) else 0f
        if (!sideways && rest < 0f && active.none { it.flags and 16 != 0 }) rest -= moveSheet(rest)
        if (!keyed) {
            // What the drag does to the keyboard is the first scroller's it moves, or, while none can, the one whose
            // edge it stretches.
            val s = mover ?: (if (rest != 0f) edged ?: active.firstOrNull() else null)
            if (s != null) {
                keyed = true
                // The keyboard follows only a drag up and down.
                dismissal.began(if (sideways && s.dismiss == Dismissal.INTERACTIVE) 0 else s.dismiss, s.dismissPadding * view.deviceScale)
            }
        }
        if (rest < 0f && refresh(rest)) return
        if (rest != 0f && edged != null) edges.pull(edged, sideways, rest, x, y)
    }

    /**
     * [rest] px toward the start that no scroller of the drag could take, so each is at its start: the innermost that
     * hears `refresh` and is not refreshing is pulled, as Material's pull to refresh takes what the list leaves before
     * its edge would stretch. Whether one was.
     */
    private fun refresh(rest: Float): Boolean {
        if (sideways) return false
        val s = pulling ?: active.firstOrNull { it.refreshes }?.takeIf { !it.refreshing && it.pull == null } ?: return false
        val parent = view.parent as? ViewGroup ?: return false
        pulling = s
        pulled -= rest
        val r = s.pull ?: Refresh(view.context).also { r ->
            s.pull = r
            attach(s, parent, r)
            sizeOverlayView(r, s.port.width().roundToInt(), s.port.height().roundToInt())
        }
        r.translationX = view.left + s.port.left
        r.translationY = view.top + s.port.top
        r.pull(pulled)
        return true
    }

    /** The pull of [s] was let go of ([lifted]) or taken by the system: past the threshold, `refresh` is sent and the
     * indicator turns until the app's `refreshing` ends ([told]); short of it, or taken, it goes. */
    private fun pulled(s: Scroller, lifted: Boolean) {
        pulling = null; pulled = 0f
        val r = s.pull ?: return
        if (!lifted || r.fraction < 1f) { unpull(s); return }
        s.seen = false
        r.refreshing()
        tell { Native.refresh(s.id) }
        view.postDelayed({ if (s.pull === r && !s.seen && !s.refreshing) unpull(s) }, UNSTARTED_MS)
    }

    /** [s]'s pull to refresh goes back up, and away. */
    private fun unpull(s: Scroller) {
        val r = s.pull ?: return
        r.hide { if (s.pull === r) s.clearPull() }
    }

    /**
     * Move the drag's scrollers by [d] px along its axis: the innermost as far as it goes, the rest to the next one
     * out (the hand-off). Each one's rows move now, where it has a node, and exact2 is told. What none could take.
     */
    private fun move(d: Float): Float {
        var rest = d
        var waits = false
        val chain = active
        for ((k, s) in chain.withIndex()) {
            if (s !in active) continue
            rescale(s, view.deviceScale)
            val at = s.at(sideways)
            val took = (at + rest).coerceIn(s.start(sideways), s.end(sideways)) - at
            if (abs(took) < 0.01f) continue
            s.own = true
            // The finger drags it from its first move (`scrolldragstart`), as a nested scroller the hand-off reaches.
            if (mode == DRAGGING && held.add(s)) {
                tell { Native.scrollDrag(s.id, false, 0f, 0f, false, 0f, 0f, false) }
                if (s !in active) continue
            }
            val px = view.deviceScale
            rescale(s, px)
            val nowAt = s.at(sideways)
            val step = (nowAt + rest).coerceIn(s.start(sideways), s.end(sideways)) - nowAt
            if (abs(step) < 0.01f) continue
            if (mover == null) mover = s
            val dx = if (sideways) step else 0f; val dy = if (sideways) 0f else step
            val seq = view.scrolled(s.id, dx, dy, s.rev)
            // Told to exact2's own thread: it is ahead of exact2 by this much until a stream includes the move.
            if (seq != 0) { sent.addLast(Sent(seq, s, dx, dy, px)); syncSent(s, px) }
            val live = s in active
            if (live) waits = waits || !s.node else if (mover === s) mover = null
            // The scrollers inside it went with it.
            for (j in 0 until k) {
                val inner = chain[j]
                if (inner !in active) continue
                inner.port.offset(-dx, -dy); inner.portTransform?.offset(-dx, -dy)
                inner.bar?.let { b -> if (b.place(view, inner)) b.invalidate() }
                inner.barH?.let { b -> if (b.place(view, inner)) b.invalidate() }
            }
            if (live) indicate(s)
            rest -= step
            if (abs(rest) < 0.01f) { rest = 0f; break }
        }
        view.placeScrolled()
        if (android.os.Build.VERSION.SDK_INT >= 35 && d != 0f) {
            val pxPerSec = if (mode == FLINGING) abs(fling.currVelocity) else abs(d) * (view.display?.refreshRate ?: 60f)
            if (pxPerSec > 0f) view.ticker?.setFrameContentVelocity(pxPerSec)
        }
        view.tick()
        if (waits) awaitScrolled()
        return rest
    }

    /** A zoomable scroller's pan ([Zooming]) moved [s] by ([dx], [dy]) px, both axes at once, within its travel. */
    private fun panBoth(s: Scroller, dx: Float, dy: Float) {
        val px = view.deviceScale
        rescale(s, px)
        val tx = (s.at(true) + dx).coerceIn(minOf(0f, s.minX), max(0f, s.maxX)) - s.at(true)
        val ty = (s.at(false) + dy).coerceIn(minOf(0f, s.minY), max(0f, s.maxY)) - s.at(false)
        if (abs(tx) < 0.01f && abs(ty) < 0.01f) return
        s.own = true
        val seq = view.scrolled(s.id, tx, ty, s.rev)
        if (seq != 0) { sent.addLast(Sent(seq, s, tx, ty, px)); syncSent(s, px) }
        indicate(s)
        if (s.node) {
            view.placeScrolled()
            view.tick()
        } else {
            awaitScrolled()
        }
    }

    /** Each scroller the reader has moved, drawn where the reader has it: its rows' node as far from where they were
     * painted as the offset is. Called after every stream too, which draws them where exact2 had them. */
    fun place() {
        for (s in scrollers.values) if (places(s)) view.group(s.id)?.let { place(s, it) }
    }

    /** Scroller [id]'s group node [g], made after the last [place]: where the reader has it, if the reader places it.
     * Whether it does. */
    fun made(id: Int, g: RenderNode): Boolean {
        val s = scrollers[id]?.takeIf(::places) ?: return false
        place(s, g)
        return true
    }

    private fun place(s: Scroller, g: RenderNode) =
        view.nativeOrigins.translate(g, s.drawnX - predictedPixel(s, true), s.drawnY - predictedPixel(s, false))

    /** Told scroller [s]'s offset in points, across ([sideways]) or down: exact2's, and with [pending] every move of it
     * no stream includes yet, a finger's or a driver's, as exact2 will take them ([PendingScrolls]). */
    private fun currentPoints(s: Scroller, sideways: Boolean, pending: Boolean = true): Float {
        val points = if (sideways) s.pointsX else s.pointsY
        if (!pending) return points
        val min = if (sideways) s.minPointsX else s.minPointsY
        val max = if (sideways) s.maxPointsX else s.maxPointsY
        return view.pendingScrolls.replay(s.id, sideways, points, min, max)
    }

    /** Where the reader has scroller [id] (boxed by its caller), once a statement told it: [Layers.ScrollSource]'s, from
     * the offset its group is placed from ([place], [ExactView.scrollBy]). */
    internal fun pointsOf(id: Int?, at: Layers.ScrollAt): Boolean {
        val s = scrollers[id] ?: return false
        if (!s.told) return false
        at.live = true
        for (axis in 0..1) {
            val across = axis == 1
            at.shown[axis] = currentPoints(s, across); at.own[axis] = currentPoints(s, across, false)
            at.drawn[axis] = if (across) s.drawnX else s.drawnY
            at.claim[axis] = if (across) s.claimX else s.claimY
        }
        return true
    }

    /** Whether [Scrolling] currently tracks scroller [id]. */
    internal fun tracks(id: Int): Boolean = scrollers.containsKey(id)
    internal fun scroller(id: Int): Scroller? = scrollers[id]
    internal val currentMode: Int get() = mode
    internal fun currentPointsOf(s: Scroller, sideways: Boolean): Float = currentPoints(s, sideways)

    /** exact2 says a driver moves scroller [id] and no longer tells the reader of it (`CanvasHost::driven` calls
     * `reader_forgets`), though no statement may have said so yet: what the reader kept of it goes, so [pointsOf] does
     * not shadow where exact2 has it. */
    internal fun forgetDriver(id: Int) {
        val s = scrollers[id] ?: return
        if (s.told && !s.own) drop(s)
    }

    /** exact2 tells the reader no more of [s]: its moves that no stream includes yet go, as exact2 rejects them, and
     * the touch's drag goes on with the scrollers it still has. */
    private fun drop(s: Scroller) {
        if (places(s)) view.pendingScrolls.reclaim(s.id)
        scrollers.remove(s.id)
        sent.removeAll { it.s === s }
        view.pendingScrolls.dropFingers(s.id)
        s.clearBar(); s.clearPull()
        if (pulling === s) { pulling = null; pulled = 0f }
        if (mode == FLINGING && s in active) { halt(); mode = IDLE }
        active = active.filter { it !== s }
        chain = chain.filter { it.s !== s }
    }

    /** Each told scroller's rows as far from where they were painted as the last statement says exact2 has moved it,
     * into [pending]'s group translations: where they go back to once the reader no longer places them ([released]),
     * and where they are until then if it does not. */
    internal fun acknowledgedBases(pending: PendingScrolls) {
        for (s in scrollers.values) {
            if (!s.node || !s.told) continue
            pending.setBase(s.id, s.drawnX - predictedPixel(s, true, false), s.drawnY - predictedPixel(s, false, false))
        }
    }

    private fun predictedPixel(s: Scroller, sideways: Boolean, pending: Boolean = true): Float =
        paintedPixel((currentPoints(s, sideways, pending) + if (sideways) s.claimX else s.claimY) * scale)

    private fun places(s: Scroller) = s.own && s.node && s.told
    /** Whether [Scrolling] places scroller [id]'s group itself ([place]). */
    fun places(id: Int): Boolean = scrollers[id]?.let(::places) == true

    /** How far scroller [id]'s rows are drawn from where they were painted, down, when the reader moves it. */
    fun shift(id: Int): Float? = scrollers[id]?.takeIf(::places)?.let { it.drawnY - predictedPixel(it, false) }

    /** Keep [s]'s pixel position, range and pending travel in the current window's pixels ([px]). */
    private fun rescale(s: Scroller, px: Float) {
        if (s.pxScale == px || px <= 0f) return
        if (s.told) {
            s.nowX = s.pointsX * px; s.nowY = s.pointsY * px
            s.minX = s.minPointsX * px; s.minY = s.minPointsY * px
            s.maxX = s.maxPointsX * px; s.maxY = s.maxPointsY * px
        } else if (s.pxScale > 0f) {
            val ratio = px / s.pxScale
            s.nowX *= ratio; s.nowY *= ratio
            s.minX *= ratio; s.minY *= ratio
            s.maxX *= ratio; s.maxY *= ratio
        }
        s.pxScale = px
        if (sent.isNotEmpty()) syncSent(s, px)
    }

    /** Recompute [s]'s pending pixel travel in [px] from [sent], replaying each move in points at its original scale. */
    private fun syncSent(s: Scroller, px: Float) {
        if (s.told) {
            val loX = minOf(0f, s.minPointsX); val hiX = maxOf(0f, s.maxPointsX)
            val loY = minOf(0f, s.minPointsY); val hiY = maxOf(0f, s.maxPointsY)
            var x = s.pointsX; var y = s.pointsY
            var dxPx = 0f; var dyPx = 0f
            var exactX = true; var exactY = true
            for (k in 0 until sent.size) {
                val m = sent[k]
                if (m.s !== s) continue
                if (m.dx != 0f) {
                    val raw = x + m.dx / m.scale
                    x = raw.coerceIn(loX, hiX)
                    if (m.scale == px && x == raw) dxPx += m.dx else exactX = false
                }
                if (m.dy != 0f) {
                    val raw = y + m.dy / m.scale
                    y = raw.coerceIn(loY, hiY)
                    if (m.scale == px && y == raw) dyPx += m.dy else exactY = false
                }
            }
            s.pendX = if (exactX) dxPx else clampPend(s.nowX, x * px, s.minX, s.maxX)
            s.pendY = if (exactY) dyPx else clampPend(s.nowY, y * px, s.minY, s.maxY)
        } else {
            var dx = 0f; var dy = 0f
            for (k in 0 until sent.size) {
                val m = sent[k]
                if (m.s !== s) continue
                dx += if (m.scale == px) m.dx else m.dx / m.scale * px
                dy += if (m.scale == px) m.dy else m.dy / m.scale * px
            }
            s.pendX = dx; s.pendY = dy
        }
    }

    /** Pending delta [target] - [now], nudged by at most 1 ULP so `now + pend` stays within `[min, max]`. */
    private fun clampPend(now: Float, target: Float, min: Float, max: Float): Float {
        var p = target - now
        if (p == 0f || min > max) return p
        val at = now + p
        if (at < min) p = Math.nextUp(p)
        else if (at > max) p = Math.nextDown(p)
        return p
    }

    /** A stream that includes the reader's moves up to number [seq] was taken. */
    fun acked(seq: Int) {
        val px = view.deviceScale
        var changed = false
        while (sent.isNotEmpty() && sent.first().seq <= seq) {
            val m = sent.removeFirst()
            changed = true
            if (!m.s.told) {
                rescale(m.s, px)
                m.s.nowX += if (m.scale == px) m.dx else m.dx / m.scale * px
                m.s.nowY += if (m.scale == px) m.dy else m.dy / m.scale * px
            }
        }
        if (sent.isEmpty()) {
            for (s in scrollers.values) { s.pendX = 0f; s.pendY = 0f }
        } else {
            for (s in scrollers.values) {
                if (s.pxScale != px) rescale(s, px)
                else if (changed) syncSent(s, px)
            }
        }
    }

    /** The publication each reply from exact2's own thread was read after ([Owner.under], [Owner.pairTo]), by the
     * reply's identity; a reply not here was read at once, so it is the newest. */
    private val replied = java.util.WeakHashMap<IntArray, Long>()

    fun replied(w: IntArray, publication: Long) {
        replied[w] = publication
    }

    /** exact2's statement with a stream ([Native.scrollers]), made in [publication] where exact2 has a thread of its
     * own ([Owner]) and 0 where it runs here. */
    fun told(w: IntArray, publication: Long = 0L) {
        scale = f(w[0])
        // A drag's travel is in the window's pixels, which exact2 divides the reader's moves by; the stream the
        // statement describes may be in another's ([scale]).
        val px = view.deviceScale
        var i = 1
        val stated = HashSet<Int>()
        while (i + STATEMENT_WORDS <= w.size) {
            val claimed = w[i + 1] and CLAIMED_FLAG != 0
            val hasPort = !claimed && w[i + 1] and PORT_FLAG != 0
            val hasTransform = w[i + 1] and TRANSFORM_FLAG != 0
            val portExtra = if (claimed) CLAIM_WORDS else if (hasPort) PORT_WORDS else 0
            val extra = portExtra + if (hasTransform) TRANSFORM_WORDS else 0
            if (i + STATEMENT_WORDS + extra > w.size) break
            val s = scrollers.getOrPut(w[i]) { Scroller(w[i]) }
            stated.add(s.id)
            s.flags = w[i + 1]
            s.pointsX = f(w[i + 3]); s.pointsY = f(w[i + 4])
            s.drawnX = f(w[i + 5]); s.drawnY = f(w[i + 6])
            s.maxPointsX = f(w[i + 7]); s.maxPointsY = f(w[i + 8])
            s.minPointsX = f(w[i + 9]); s.minPointsY = f(w[i + 10])
            // A claimed scroller's record carries its content displacement and reached port; an unclaimed scroller
            // with PORT_FLAG carries its updated painted port when layout moves it
            s.claimX = if (claimed) f(w[i + 11]) else 0f; s.claimY = if (claimed) f(w[i + 12]) else 0f
            // Keep the port a reply read after this publication gave
            if ((claimed || hasPort) && (publication > s.portPublication || publication == s.portPublication && !s.portReplied)) {
                val p = i + if (claimed) 13 else 11
                s.port.set(f(w[p]), f(w[p + 1]), f(w[p]) + f(w[p + 2]), f(w[p + 1]) + f(w[p + 3]))
                s.portPublication = publication; s.portReplied = false
            }
            s.nowX = s.pointsX * px; s.nowY = s.pointsY * px
            s.minX = s.minPointsX * px; s.minY = s.minPointsY * px
            s.maxX = s.maxPointsX * px; s.maxY = s.maxPointsY * px
            s.pxScale = px
            val reset = s.told && w[i + 2] != s.rev
            if (reset) {
                // The app moved it: what the reader sent under the old revision is dropped there and here, and a
                // fling that was moving it ends. A finger that is dragging it goes on from where the app put it.
                sent.removeAll { it.s === s }
                view.pendingScrolls.dropFingers(s.id)
                s.pendX = 0f; s.pendY = 0f
                if (mode == FLINGING && (s in held || (held.isEmpty() && s in active))) { halt(); mode = IDLE }
                if (zooming.flinging(s)) zooming.halt()
            }
            s.rev = w[i + 2]
            s.told = true
            if (!reset && sent.isNotEmpty()) syncSent(s, px)
            if (scale > 0f) view.layers.statedScroller(s.id, s.pointsX, s.pointsY, s.drawnX, s.drawnY, scale, s.claimX, s.claimY)
            view.pendingScrolls.stated(s.id, s.pointsX, s.pointsY, s.minPointsX, s.maxPointsX, s.minPointsY, s.maxPointsY, s.claimX, s.claimY)
            val transformChanged = if (publication >= s.portPublication || s.portTransform == null) {
                updatePortTransform(s, w, i + STATEMENT_WORDS + portExtra, hasTransform)
            } else false
            // A claim, port or transform update refits active indicators when their geometry, range, or offset changed
            if (claimed || hasPort || transformChanged) reframe(s)
            // A refresh this reader's pull began ends when the app's `refreshing` that followed it does.
            s.pull?.takeIf { it.spinning && !it.leaving }?.let { if (s.refreshing) s.seen = true else if (s.seen) unpull(s) }
            i += STATEMENT_WORDS + extra
        }
        // A scroller the statement no longer has is gone (its node went, or a driver took it over): what the reader
        // kept for it goes with it.
        if (scrollers.size <= stated.size) return
        for (s in scrollers.values.filter { s -> s.told && s.id !in stated }) drop(s)
    }

    /** A driver from outside scrolls ([ExactView.scrollBy]): the scrollers are exact2's to place again. */
    fun released() {
        if (mode == FLINGING) { halt(); mode = IDLE }
        zooming.halt()
        for (s in scrollers.values) {
            if (places(s)) view.pendingScrolls.reclaim(s.id)
            s.own = false
        }
    }

    /** The activity stopped, or a touch took a fling: the fling ends where it is. */
    fun halt() {
        fling.forceFinished(true)
        frames.removeFrameCallback(flinger)
    }

    /** Deliver the owner's shared-list release only to the finger that lifted. */
    fun onHeightRelease(action: Int): ((IntArray) -> Unit)? {
        if (action != MotionEvent.ACTION_UP) return null
        val finger = serial
        return { words -> heightReleased(finger, words) }
    }

    fun heightReleased(finger: Int, words: IntArray) {
        val id = words[0]
        val list = scrollers[id]
        // The next down settles the old drag on the owner thread before starting its own.
        if (finger != serial) return
        val at = chain.indexOfFirst { it.s === list }
        if (list == null || at < 0 || mode == DRAGGING || mode == FLINGING) {
            tell { Native.scrollDrag(id, true, 0f, 0f, false, 0f, 0f, false) }
            return
        }
        sideways = false
        active = chain.drop(at).filter { it.y }.map { it.s }
        held.add(list)
        dragFrom = chain[at].startY
        val speed = if (finger == liftSerial) liftX * Float.fromBits(words[2]) + liftY * Float.fromBits(words[3]) else Float.fromBits(words[1])
        release(true, speed.coerceIn(-maxFling.toFloat(), maxFling.toFloat()))
        sharedFling = mode == FLINGING
    }

    private fun release(lifted: Boolean, listVelocity: Float? = null) {
        var v = listVelocity ?: 0f
        val t = tracker
        if (lifted && listVelocity == null && t != null) {
            t.computeCurrentVelocity(1000, maxFling.toFloat())
            v = -(if (sideways) t.getXVelocity(pointer) else t.getYVelocity(pointer))
        }
        // The keyboard follows the finger, whichever of the sheet and the list takes its velocity.
        dismissal.lifted(if (sideways) 0f else -v)
        if (settleSheet(v)) v = 0f
        pulling?.let { s -> lifted(v, false); mode = IDLE; pulled(s, lifted); return }
        val stretched = edges.release(edged())
        if (!stretched && snap(v) != null) { lifted(v, mode == FLINGING); return }
        if (stretched || abs(v) < minFling || active.isEmpty()) { lifted(v, false); mode = IDLE; return }
        mode = FLINGING
        flingAt = 0
        // Unbounded, as RecyclerView flings: each frame's travel is clamped by the scrollers themselves, whose ends
        // may move while it runs.
        if (sideways) fling.fling(0, 0, v.toInt(), 0, Int.MIN_VALUE, Int.MAX_VALUE, 0, 0)
        else fling.fling(0, 0, 0, v.toInt(), 0, 0, Int.MIN_VALUE, Int.MAX_VALUE)
        lifted(v, true)
        frames.postFrameCallback(flinger)
    }

    /** How a list's areas around a release's projection are asked for ([ExactView.snapsAround]). */
    internal var snapsAround: (Int, Boolean, Float, Float, (IntArray) -> Unit) -> Unit = view::snapsAround

    /**
     * The drag's innermost scroller snaps along the drag's axis (LLP 1008 §9): it comes to rest where [snapRest] says,
     * from where the platform's fling at [v] px/s would have left it, and settles there in ViewPager's time. At its end
     * and flung on past it, it does not: the fling goes on to the scrollers outside. Its target before clamping to the latest range; a
     * list's `proximity` snap that the areas the touch told leave free returns null, and may still settle once the
     * areas around the projection arrive ([aimAgain]).
     */
    private fun snap(v: Float): Float? {
        val s = active.firstOrNull() ?: return null
        val axis = if (sideways) 0 else 1
        if (s.snapPort[axis] <= 0f || s.snaps[axis].isEmpty()) return null
        rescale(s, view.deviceScale)
        val at = s.at(sideways)
        val start = s.start(sideways)
        val end = s.end(sideways)
        if ((v < 0f && at <= start) || (v > 0f && at >= end)) return null
        val flung = abs(v) >= minFling
        var projected = at
        if (flung) {
            if (sideways) fling.fling(0, 0, v.toInt(), 0, Int.MIN_VALUE, Int.MAX_VALUE, 0, 0)
            else fling.fling(0, 0, 0, v.toInt(), 0, 0, Int.MIN_VALUE, Int.MAX_VALUE)
            projected += if (sideways) fling.finalX else fling.finalY
            fling.forceFinished(true)
        }
        val way = if (flung) (if (v > 0f) 1 else -1) else 0
        val target = snapRest(s.snaps[axis], s.stops[axis], projected, at, dragFrom, way, s.snapMandatory, s.snapPort[axis])
        if (target == null && !s.snapList) return null
        if (target != null) {
            val d = (target.coerceIn(start, end) - at).roundToInt()
            val landing = at + d
            tell { Native.snapTarget(s.id, axis == 1, target, landing) }
            // ViewPager's settle: four times as long as the finger's speed would take to cover it, within its bound;
            // a release too slow to fling takes the platform's default scroll duration.
            settle(d, if (flung) settleMs(d, v) else SNAP_MS)
        }
        // A list told only the areas around where the touch landed: those around the projection, and an `always` one
        // on the way, are asked for now, and the settle (or the fling) is aimed again with them.
        if (s.snapList) {
            val aim = Aim(serial, s.rev, axis, projected, at, dragFrom, way, target != null)
            snapsAround(s.id, !sideways, at, projected) { w -> aimAgain(s, aim, w) }
        }
        return target
    }

    /** ViewPager's settle time over [d] px for a finger, or a fling, moving at [v] px/s. */
    private fun settleMs(d: Int, v: Float) = (4000f * abs(d) / abs(v)).roundToInt().coerceIn(100, SNAP_MAX_MS)

    /** A release's snap, as [snap] decided it: for touch [touch], the scroller at revision [rev], and whether it
     * [settles] (else it flings, or rests, unsnapped). */
    private class Aim(
        val touch: Int, val rev: Int, val axis: Int, val projected: Float, val release: Float, val start: Float, val way: Int,
        val settles: Boolean,
    )

    /** When the snap's settle of [d] px is to end. */
    private var settleEnds = 0L

    /** Settle the drag's scrollers [d] px along its axis in [ms]. */
    private fun settle(d: Int, ms: Int) {
        fling.forceFinished(true)
        frames.removeFrameCallback(flinger)
        if (d == 0) { mode = IDLE; return }
        fling.startScroll(0, 0, if (sideways) d else 0, if (sideways) 0 else d, ms)
        settleEnds = SystemClock.uptimeMillis() + ms
        mode = FLINGING
        flingAt = 0
        frames.postFrameCallback(flinger)
    }

    /**
     * A list's areas around its release's projection arrived ([Native.snapsAround]): merged with those the touch told,
     * and the settle aimed again where [snapRest] now says, in the time it had left (a fling that was not snapping, in
     * ViewPager's time at its speed), unless another touch began since or the app scrolled the list (a new revision).
     * A rest past the areas the touch told is otherwise the last of them, behind the projection.
     */
    private fun aimAgain(s: Scroller, aim: Aim, w: IntArray) {
        if (aim.touch != serial || aim.rev != s.rev || active.firstOrNull() !== s || (mode != FLINGING && mode != IDLE)) return
        mergeSnaps(s, aim.axis, w)
        val target = snapRest(s.snaps[aim.axis], s.stops[aim.axis], aim.projected, aim.release, aim.start, aim.way, s.snapMandatory,
            s.snapPort[aim.axis]) ?: return
        rescale(s, view.deviceScale)
        val at = s.at(sideways)
        val d = (target.coerceIn(s.start(sideways), s.end(sideways)) - at).roundToInt()
        val landing = at + d
        tell { Native.snapTarget(s.id, aim.axis == 1, target, landing) }
        if (d == 0 && mode == IDLE) return
        val ms = when {
            aim.settles -> (settleEnds - SystemClock.uptimeMillis()).toInt().coerceIn(100, SNAP_MAX_MS)
            mode == FLINGING && fling.currVelocity > 0f -> settleMs(d, fling.currVelocity)
            else -> SNAP_MS
        }
        settle(d, ms)
    }

    /** The finger let go of the drag at [v] px/s along its axis, positive as the offset grows (`VelocityTracker`'s,
     * negated): exact2 is told of each scroller it moved, with where that will rest, which is where [fling] ends
     * (exact2 clamps it to the scroller's range) when it [flings] and where it is otherwise; before the fling's first
     * frame, so its `scrolldragend` precedes the fling's `scroll`s. With nothing thrown the scroll is over, and its
     * `scrollend` comes now; a fling's comes when it stops ([rested]). */
    private fun lifted(v: Float, flings: Boolean) {
        val travel = if (!flings) 0f else (if (sideways) fling.finalX else fling.finalY).toFloat()
        val vx = if (sideways) v else 0f; val vy = if (sideways) 0f else v
        val px = view.deviceScale
        for (s in held) {
            rescale(s, px)
            val restX = s.at(true) + (if (sideways) travel else 0f)
            val restY = s.at(false) + (if (sideways) 0f else travel)
            tell { Native.scrollDrag(s.id, true, vx, vy, true, restX, restY, flings) }
        }
        if (!flings) held.clear()
    }

    /** The fling the drag threw stopped: exact2 is told ([Native.flingEnded]; each scroller's `scrollend`). */
    private fun rested() {
        for (s in held) tell { Native.flingEnded(s.id) }
        held.clear()
    }

    /** [f], a call that tells exact2 of a drag, on its thread behind the moves sent before, or here. */
    private fun tell(f: () -> Unit) {
        if (!view.started) return
        val o = view.owner
        if (o != null) { o.call(f); return }
        f()
        view.pump()
    }

    private val flinger: Choreographer.FrameCallback = Choreographer.FrameCallback {
        if (mode != FLINGING) return@FrameCallback
        if (!fling.computeScrollOffset()) { mode = IDLE; view.timerReport(); return@FrameCallback }
        val at = if (sideways) fling.currX else fling.currY
        val d = (at - flingAt).toFloat()
        flingAt = at
        var done = fling.isFinished
        if (d != 0f) {
            val rest = move(d)
            if (rest != 0f) {
                // Every scroller is at its end: what is left of the fling goes into the edge.
                edged()?.let { s -> edges.absorb(s, sideways, rest > 0f, fling.currVelocity.toInt()) }
                fling.forceFinished(true)
                done = true
            }
        }
        if (done || mode != FLINGING) mode = IDLE else frames.postFrameCallback(flinger)
        view.timerReport()
    }

    /** The scroller whose edge stretches: the innermost of the drag that has a node to stretch. */
    private fun edged(): Scroller? = active.firstOrNull { it.node }

    /** What the view draws for scroller [id]'s rows in place of their node, once an edge of it has stretched. */
    fun holder(id: Int): RenderNode? = edges.holder(id)

    // The indicators: the platform's scrollbar (`ScrollIndicator.kt`).

    // A frame can retire a scroller during the root's display-list traversal. Decorations
    // belong to its visual overlay, whose children are drawn after the root's ordinary children.
    private fun attach(s: Scroller, parent: ViewGroup, decoration: View) {
        val overlay = parent.overlay
        s.overlay = overlay
        overlay.add(decoration)
    }

    /** [s] moved: its indicator shows where it is. */
    private fun indicate(s: Scroller) = showIndicators(view, s) { rescale(s, view.deviceScale) }

    /** [s]'s port moved with no move of its own: the indicators it shows take the port, their fade as it was. */
    private fun reframe(s: Scroller) = reframeIndicators(view, s) { rescale(s, view.deviceScale) }

    private fun f(bits: Int) = java.lang.Float.intBitsToFloat(bits)

    internal companion object {
        private const val STATEMENT_WORDS = 11
        /** A statement's scroller whose claim's record of [CLAIM_WORDS] follows: claimed, or its claim just released (`presenter/scrollers.rs`). */
        const val CLAIMED_FLAG = 1024
        const val PORT_FLAG = 2048
        const val TRANSFORM_FLAG = 4096
        private const val CLAIM_WORDS = 6
        private const val PORT_WORDS = 4
        private const val TRANSFORM_WORDS = 12
        /** A touch's answer: the scroller zooms, and a double tap there zooms it (`presenter/scrollers.rs`). */
        const val ZOOM_FLAG = 256
        const val DOUBLE_TAP_FLAG = 512
        /** The bits of a scroller's flags its statement is the authority on, and a hit answer only before one. */
        const val SAID = 4 or 8 or 16 or 32 or 192 or (0x7FFF shl 16)

        /** How long after a pull sent `refresh` an app that set no `refreshing` keeps the indicator turning: the iOS
         * host's wait for UIKit's control (`ScrollViewIOS.swift`). */
        const val UNSTARTED_MS = 350L
        const val IDLE = 0
        /** A touch is down and exact2 has it; whether it becomes a scroll is not known yet. */
        const val WATCHING = 1
        /** The touch is a gesture of exact2's own: nothing of it scrolls. */
        const val THEIRS = 2
        const val DRAGGING = 3
        const val FLINGING = 4
        const val TOP = 0
        const val BOTTOM = 1
        const val LEFT = 2
        const val RIGHT = 3
        /** `Scroller`'s default duration, and ViewPager's longest settle. */
        const val SNAP_MS = 250
        const val SNAP_MAX_MS = 600
        /** An edge's stretch, and the distance it is read by, are Android 12's (`EdgeEffect.getDistance`). */
        val STRETCH = android.os.Build.VERSION.SDK_INT >= 31
    }
}
