package dev.exact.canvas

import android.graphics.Matrix
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs
import kotlin.math.hypot

/**
 * Touch arbitration for the reader (LLP 1133.008 D8, LLP 1133.021 §9). Hold events behind the down's hit reply,
 * including subsequent contacts, then replay through the same dispatch path. Hosted views and fields use Android's
 * scroll interception rule; a child can disallow interception through its parent chain.
 */
internal class Contacts(private val view: ExactView, private val scrolling: Scrolling) {
    var pendingDrive: AgentModuleFinger? = null
    private var driving: AgentModuleFinger? = null
    fun dispatch(event: MotionEvent, send: () -> Boolean): Boolean {
        driving = pendingDrive?.takeIf { it.matches(event) }
        return try { send() } finally { driving = null }
    }
    internal val sequence get() = serial
    private class Queued(val event: MotionEvent, val primary: Boolean?)
    private val module = ModuleContact { target, matrix -> view.natives?.transform(target, matrix) == true }
    private val pending = ArrayDeque<Queued>()
    private val candidateEvents = ArrayList<Queued>()
    private var candidate: View? = null
    private var originX = 0f
    private var originY = 0f
    private var downX = 0f
    private var downY = 0f
    private var downTime = 0L
    private var tool = 0
    private var primary = -1
    private val keptByChild: (Crossing) -> Boolean = { considerHostedCrossing(it, null) }
    /** Down-time gesture claim policy decoded once from [Native.under]. */
    private var policy = TouchPolicy.NONE
    /** Drag axes declared by the active hosted view for this contact (sampled on admission). */
    private var hostedAxes = 0
    private var longPresses = 0
    private var contextPending = false
    private var serial = 0
    private var waiting = false
    /** A drag that caught a fling goes ahead of its hit reply, which is yet to come; and whether it has had an event. */
    private var ahead = false
    private var followed = false
    private var stopped = false
    private var engine = false
    private var field = false
    /** Whether the hosted view under the finger could scroll the way the finger went past the slop; null before. */
    private var scrollsAlong: Boolean? = null
    val fieldKeeps get() = field && view.fields?.keeps == true
    private val slop = ViewConfiguration.get(view.context).scaledTouchSlop
    /** When the contact that is down becomes a long press (uptime ms; 0: none armed). */
    private var heldAt = 0L
    private val held = Runnable {
        // Behind an unanswered hit the long press waits for its place among the held events ([drain]).
        if (waiting) return@Runnable
        heldAt = 0L
        if (!stopped && engine) {
            Exact.touched = android.os.SystemClock.uptimeMillis()
            if (module.owned || candidate != null) {
                val token = serial
                waiting = true
                // Let queued pointers preempt the menu before sending the long-press action to the owner.
                view.ask(downX, downY, tool) {
                    if (token == serial && !stopped) {
                        if (pending.any { it.event.actionMasked == MotionEvent.ACTION_POINTER_DOWN }) {
                            finishHold(null)
                        } else {
                            DragOut.held(downTime); view.forward(4, downX, downY, tool, -1L, at = -1L)
                            view.ask(downX, downY, tool) { words ->
                                if (token == serial && !stopped) finishHold(words)
                            }
                        }
                    }
                }
            } else if (contextPending) {
                longPress()
            } else {
                val token = serial
                waiting = true
                view.textSelection.begin(downX, downY) { took ->
                    if (token == serial && !stopped) {
                        if (took) {
                            endEngine(); scrolling.yieldToHosted()
                            waiting = false
                            drain()
                        } else longPress()
                    }
                }
            }
        }
    }

    /** The long press to exact2. One it took (its menu, or a drag that lifts as the finger moves on, LLP 1094.000 D7) keeps
     * the rest of the contact from a scroller, which would otherwise claim the finger's next move along its axis. */
    private fun longPress() {
        DragOut.held(downTime); view.forward(4, downX, downY, tool, -1L, at = -1L)
        val token = serial
        // The moves that come meanwhile wait for the answer ([drain]), so a scroller cannot claim one first.
        waiting = true
        view.ask(downX, downY, tool) { words ->
            if (token == serial && !stopped) {
                if (longPressesIn(words) != longPresses) scrolling.yieldToHosted()
                waiting = false
                drain()
            }
        }
    }

    /** The count of long presses exact2 has taken, in a hit reply ([Native.under]). */
    private fun longPressesIn(words: IntArray): Int {
        val at = 3 + 11 * words.getOrElse(1) { 0 } +
            (if (TouchPolicy.decode(words.getOrElse(0) { 0 }).hasNestedSheet) 5 else 0)
        return words.getOrElse(at + 7) { longPresses }
    }

    private fun finishHold(words: IntArray?) {
        waiting = false
        val additional = pending.any { it.event.actionMasked == MotionEvent.ACTION_POINTER_DOWN }
        if (!additional && words != null && longPressesIn(words) != longPresses) {
            dropCandidate(); module.cancel(); hostedAxes = 0
            if (!TouchPolicy.decode(words[0]).arrange) endEngine() // A lifted reorder row still follows this contact.
            scrolling.yieldToHosted()
        } else {
            contextPending = false
            admit()
        }
        drain()
    }

    fun hold(e: MotionEvent?) {
        view.removeCallbacks(held)
        heldAt = 0L
        if (e == null || scrolling.caughtSharedFling) return
        heldAt = e.eventTime + ViewConfiguration.getLongPressTimeout()
        view.postDelayed(held, (heldAt - android.os.SystemClock.uptimeMillis()).coerceAtLeast(0))
    }

    fun awaiting(target: View) = candidate === target

    fun resume() { stopped = false }

    fun started() { if (view.started) drain() }

    fun stop() {
        stopped = true; serial++; waiting = false; ahead = false
        view.textSelection.stop()
        hold(null)
        for (q in pending) q.event.recycle()
        pending.clear(); dropCandidate(); module.clear(); hostedAxes = 0; policy = TouchPolicy.NONE; scrollsAlong = null; releaseInterception()
        if (field) view.fields?.cancel()
        if (engine) view.forward(3, downX, downY, tool, 0L, at = -1L)
        view.fingers.cancel(notify = !engine)
        engine = false; field = false
    }

    fun retired(v: View) {
        if (module.retired(v)) { hostedAxes = 0; scrollsAlong = null; endEngine(); scrolling.yieldToHosted(); releaseInterception() }
        if (candidate === v) dropCandidate()
    }

    fun scrollClaimed(x: Float, y: Float, tool: Int) {
        dropCandidate(); module.cancel(); hostedAxes = 0; scrollsAlong = null; hold(null); releaseInterception()
        if (field) view.fields?.cancel()
        if (engine) view.forward(3, x, y, tool, 0L, at = -1L)
        view.fingers.cancel(notify = !engine)
        field = false; engine = false
    }

    private fun enqueue(e: MotionEvent, primary: Boolean?) {
        val last = pending.lastOrNull()?.event
        if (e.actionMasked == MotionEvent.ACTION_HOVER_MOVE &&
            last?.actionMasked == MotionEvent.ACTION_HOVER_MOVE && last.deviceId == e.deviceId) {
            pending.removeLast().event.recycle()
        }
        pending.addLast(Queued(MotionEvent.obtain(e), primary))
    }

    fun touch(e: MotionEvent, arrivedPrimary: Boolean? = null): Boolean {
        if (stopped) return true
        val isPrimary = arrivedPrimary ?: view.fingers.downPrimary(e)
        if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN) hold(null)
        if (!view.started) {
            if (pending.isNotEmpty() || e.actionMasked == MotionEvent.ACTION_DOWN) enqueue(e, isPrimary)
            if (pending.size > HELD) {
                for (held in pending) held.event.recycle()
                pending.clear()
            }
            return true
        }
        if (ahead && e.actionMasked != MotionEvent.ACTION_DOWN) {
            // A second finger may pinch a scroller that only the reply names.
            if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN) waiting = true else if (!waiting) followed = true
        }
        if (waiting) {
            enqueue(e, isPrimary)
            if (pending.size > HELD) abandon()
            return true
        }
        val down = e.actionMasked == MotionEvent.ACTION_DOWN
        if (down) {
            module.clear(); dropCandidate(); hostedAxes = 0; policy = TouchPolicy.NONE; hold(null); releaseInterception()
            downX = e.x; downY = e.y; downTime = e.downTime; tool = e.tool(0)
            primary = e.getPointerId(0)
            engine = false; field = false; scrollsAlong = null
            view.fingers.began(e)
            val caughtFling = scrolling.touch(e)
            field = !caughtFling && view.fields?.touch(e, isPrimary) == true
            val token = ++serial
            val scrollToken = scrolling.serial
            // The list has a touch that caught its fling: its drag and its lift wait for no answer, which comes after
            // whatever the exact thread is painting, unless a hosted view there may yet take the touch.
            val drags = caughtFling && driving == null && scrolling.drags && view.natives?.mayTake(e.x, e.y) != true
            val fieldToken = view.fields?.serial ?: 0
            val first = MotionEvent.obtain(e)
            waiting = !drags; ahead = drags; followed = false
            // A driven down needs the admission result before it can answer the socket.
            val finger = driving
            fun hit(words: IntArray) {
                try {
                    if (token != serial || stopped) return
                    if (field) {
                        field = view.fields?.under(fieldToken, words.getOrElse(2) { 0 }) == true
                        engine = !field
                    }
                    if (engine) hold(first)
                    scrolling.under(scrollToken, words)
                    policy = TouchPolicy.decode(words.getOrElse(0) { 0 })
                    val at = 3 + 11 * words.getOrElse(1) { 0 } + (if (policy.hasNestedSheet) 5 else 0)
                    longPresses = longPressesIn(words)
                    contextPending = words.getOrElse(at + 12) { 0 } != 0
                    if (!field && !followed && words.size >= at + 13) {
                        val session = (words[at + 8].toLong() and 0xffffffffL) or (words[at + 9].toLong() shl 32)
                        candidate = view.natives?.taker(words[at], words[at + 5], words[at + 6], session)
                        if (finger != null && candidate !== finger.target) candidate = null
                        originX = Float.fromBits(words[at + 10]); originY = Float.fromBits(words[at + 11])
                        if (candidate != null) {
                            if (caughtFling) { engine = true; view.fingers.relay(first, isPrimary); hold(first) }
                            candidateEvents.add(Queued(MotionEvent.obtain(first), isPrimary))
                            if (!contextPending) admit()
                        }
                    }
                    waiting = false; ahead = false
                    drain()
                } finally { first.recycle() }
            }
            // Read the hit before pointerdown can change its touch-action. Admit it after forwarding down.
            val x = e.x; val y = e.y; val downTool = tool
            var dispatchingDown = true
            var inlineReply: IntArray? = null
            if (finger == null) {
                view.ask(x, y, downTool) { if (dispatchingDown) inlineReply = it else hit(it) }
            } else {
                inlineReply = view.owner?.ask { Native.under(x, y, downTool) } ?: Native.under(x, y, downTool)
            }
            if (token == serial && !stopped && !field && !caughtFling) { engine = true; view.fingers.relay(e, isPrimary) }
            dispatchingDown = false
            inlineReply?.let(::hit)
            return true
        }
        if (candidate != null) {
            candidateEvents.add(Queued(MotionEvent.obtain(e), isPrimary))
            if (candidateEvents.size >= 240 || e.actionMasked == MotionEvent.ACTION_CANCEL) admit(false)
            else if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN) admit()
            else {
                val cross = crossingSample(e)
                if (cross != null) {
                    // Offered its down, the view may yet ask to keep the drag from a sheet or claim its own axis.
                    val axes = candidate?.let { view.natives?.dragAxes(it) } ?: 0
                    admit(!policy.claimsHosted(cross, true, axes))
                } else if (e.actionMasked == MotionEvent.ACTION_UP) admit()
            }
            return true
        }
        val isMove = e.actionMasked == MotionEvent.ACTION_MOVE
        val up = e.actionMasked == MotionEvent.ACTION_UP
        val cross = if (isMove || up) crossingSample(e) else null
        val prefix = if (isMove && e.historySize > 0 && (engine || module.active)) object : (Int) -> Unit {
            var count = 0
                private set
            override fun invoke(sample: Int) {
                if (sample <= count) return
                if (module.active) module.moveSamples(e, count, sample)
                else if (engine) view.fingers.moveHistory(e, count, sample, scrolling.engineCrossing)
                count = sample
            }
        } else null
        val child: ((Crossing) -> Boolean)? = if (isMove && module.active) {
            if (prefix == null) keptByChild else { c -> considerHostedCrossing(c, prefix) }
        } else null
        if (isMove && cross != null) {
            child?.invoke(cross)
        } else if (module.active && e.actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            if (engine) endEngine()
            scrolling.yieldToHosted()
        }
        val openAxes = scrolling.openAxes
        if (scrolling.touch(e, disallowScrolling(e), heard = engine, crossing = cross, decided = isMove,
                keptByChild = child, beforeCrossing = prefix)) {
            driving?.scrolled = true
            hold(null); return true
        }
        if (openAxes != scrolling.openAxes && scrollsAlong == false) scrollsAlong = null
        if (field && view.fields?.touch(e, isPrimary) == true) { hold(null); return true }
        val exactCross = scrolling.engineCrossing
        val forwarded = prefix?.count ?: 0
        if (module.owned) {
            if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) endEngine()
            val to = if (forwarded == 0) module.deliver(e) else module.moveSamples(e, forwarded, e.historySize + 1)
            driving?.received(to, e.actionMasked)
            if (e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) {
                hostedAxes = 0; scrollsAlong = null; releaseInterception()
            }
            return true
        }
        val action = view.fingers.touch(e, exactCross, forwarded, isPrimary)
        if (action < 0) return true
        if (action != 2 || cross != null) hold(null)
        if (action == 1) Exact.touched = e.eventTime
        if (engine) view.fingers.forward(e, action, exactCross, includeHistory = forwarded == 0, primary = isPrimary)
        if (action == 1 || action == 3) engine = false
        return true
    }

    /** A hosted view gets first use of its declared drag axis or WebView travel unless Exact has a hard claim. */
    private fun considerHostedCrossing(c: Crossing, beforeCrossing: ((Int) -> Unit)?): Boolean {
        if (!module.active) return false
        val along = scrollsAlong == true || keepsAxis(c.dx, c.dy, c.sideways)
        scrollsAlong = along
        fun keeps() = along || view.natives?.keeps == true
        if (engine && policy.claimsHosted(c, keeps(), hostedAxes)) {
            beforeCrossing?.invoke(c.sampleIndex)
            if (policy.claimsHosted(c, keeps(), hostedAxes)) {
                module.clear(); hostedAxes = 0; scrollsAlong = null; releaseInterception()
                return false
            }
        }
        if (keeps()) {
            if (engine) endEngine()
            scrolling.yieldToHosted()
            return true
        }
        return false
    }

    private fun keepsAxis(dx: Float, dy: Float, sideways: Boolean = abs(dx) > abs(dy)): Boolean {
        val axis = if (sideways) NativeModule.DRAG_HORIZONTAL else NativeModule.DRAG_VERTICAL
        return hostedAxes and axis != 0 || module.scrolls(sideways, if (sideways) dx else dy)
    }

    /** Whether scrolling (including a zoomable scroller's Euclidean-slop pan) must yield on [e]. */
    private fun disallowScrolling(e: MotionEvent): Boolean {
        if (!module.active) return false
        if (view.natives?.keeps == true || scrollsAlong == true) return true
        if (scrollsAlong != null || e.actionMasked != MotionEvent.ACTION_MOVE) return false
        for (h in 0..e.historySize) {
            val dx = e.sampleX(0, h) - downX; val dy = e.sampleY(0, h) - downY
            if (hypot(dx, dy) > slop && keepsAxis(dx, dy)) return true
        }
        return false
    }

    private fun crossingSample(e: MotionEvent): Crossing? {
        val i = e.findPointerIndex(primary)
        if (i < 0 || scrolling.openAxes == 0) return null
        return Crossing.of(downX, downY, slop.toFloat(), e.historySize + 1,
            { e.sampleX(i, it) }, { e.sampleY(i, it) }, scrolling.openAxes)
    }

    private fun admit(offer: Boolean = true) {
        val v = candidate ?: return
        val events = candidateEvents.toList()
        candidateEvents.clear(); candidate = null
        hold(null)
        if (offer && module.begin(v, events.first().event, originX, originY, place = view.natives?.placesFrame(v) != true)) {
            hostedAxes = view.natives?.dragAxes(v) ?: 0
            pendingDrive?.offered(v, events.first().event)
            scrolling.hosted()
            // Android starts its long-click timer on down. Keep Exact's contact until movement chooses an axis,
            // so a native button can recognize a hold without taking the surrounding row's swipe.
            if (!policy.anyClaim) endEngine()
        } else {
            hostedAxes = 0
            releaseInterception()
            if (scrolling.dragging) endEngine()
        }
        // A declined down leaves the scroller's tracker intact, including a down that stopped a fling.
        for (q in events.drop(1)) touch(q.event, q.primary)
        for (q in events) q.event.recycle()
    }

    private fun releaseInterception() { view.natives?.requestDisallowInterceptTouchEvent(false) }

    private fun endEngine() {
        hold(null)
        if (engine) view.forward(3, downX, downY, tool, 0L, at = -1L)
        view.fingers.cancel(notify = !engine)
        engine = false
    }

    private fun dropCandidate() {
        candidate = null
        for (q in candidateEvents) q.event.recycle()
        candidateEvents.clear()
    }

    /** Abandon an unanswered hit with [HELD] events behind it for a definite recipient, including the field's held
     * down. */
    private fun abandon() {
        serial++; waiting = false; ahead = false; hold(null)
        if (field) view.fields?.let { it.under(it.serial, 0) }
        field = false; engine = true
        dropCandidate(); module.clear(); hostedAxes = 0; policy = TouchPolicy.NONE; scrollsAlong = null
        scrolling.yieldToHosted()
        drain()
    }

    /** Whether hover [e] ([Hover.heard]) waits behind the events held for a hit reply, at ([x], [y]), the window's
     * pixels as it came: the pointer moved after them, so exact2 hears it after them ([drain]). */
    fun holds(e: MotionEvent, x: Float, y: Float): Boolean {
        if (!waiting || pending.isEmpty()) return false
        pending.addLast(Queued(MotionEvent.obtain(e).also { it.setLocation(x, y) }, null))
        if (pending.size > HELD) abandon()
        return true
    }

    /** The events held behind a hit reply, in order, a hover among them told as it came ([holds]). A long press whose
     * time came while they were held goes before the first of them at or past that time, as it would have had the
     * reply come at once. */
    private fun drain() {
        while (view.started && !waiting && !stopped && pending.isNotEmpty()) {
            if (heldAt > 0L && pending.first().event.eventTime >= heldAt) {
                view.removeCallbacks(held)
                held.run()
                continue
            }
            val q = pending.removeFirst()
            try { if (q.event.isHover) view.hover.told(q.event, q.event.x, q.event.y) else touch(q.event, q.primary) } finally { q.event.recycle() }
        }
    }
}

/** The events [Contacts] holds behind a hit reply at most: past them it abandons the reply. */
private const val HELD = 240

/** How far past a hosted view its touches may land, in dp: its padding, its border and its `hitSlop`, which only exact2
 * knows. */
private const val REACH = 48f

/** Whether [v] may be under ([x], [y]) of the reader: drawn within [REACH] of it, its clip aside, or not placed yet. */
internal fun Natives.mayBeAt(v: View, x: Float, y: Float): Boolean {
    val to = Matrix(); val from = Matrix()
    if (v.width == 0 || v.height == 0 || !transform(v, to) || !to.invert(from)) return true
    val at = floatArrayOf(x, y).also(from::mapPoints)
    val reach = from.mapRadius(REACH * v.resources.displayMetrics.density)
    return at[0] >= -reach && at[1] >= -reach && at[0] < v.width + reach && at[1] < v.height + reach
}
