package dev.exact.canvas

import android.graphics.Matrix
import android.graphics.RenderNode
import java.nio.IntBuffer

/** Unknown ops must reach the caller: they also disqualify the glyph-only recording path. */
internal inline fun Structure.walkColorLayer(ops: IntArray, visit: (Int) -> Unit) {
    val b = IntBuffer.wrap(ops)
    var i = 0
    while (i < ops.size) {
        visit(i)
        i = when (ops[i]) {
            1, 2, 4, 5, 6, 7, 9, 19, 40, 45, 46, 47, 49 -> end(b, i)
            else -> ops.size
        }
    }
}

/** A scroll offset of [pixels] device pixels as the painter draws it: quantized to 1/64 pixel, then rounded half up
 * (host/painted/src/paint/grid.rs). */
internal fun paintedPixel(pixels: Float): Float {
    val subpixels = pixels.toDouble() * 64
    val quantized = if (subpixels < 0) -Math.round(-subpixels) else Math.round(subpixels)
    return Math.floor(quantized / 64.0 + 0.5).toFloat()
}

/**
 * Nodes exact2's reader animates (host/painted/src/lower.rs): each a RenderNode drawn by reference from its row (op 29),
 * recorded from op 30, moved and faded from its keyframes (op 31) as a browser's compositor plays them, so no row is
 * recorded again for them. The sampling is the engine's (exact2's motion/src/animation.rs: phases, fill, iterations,
 * direction, keyframe intervals and their easings), on the engine's clock (op 33) for clock tracks (mode 0) or
 * event-driven on live scroll offsets for scroll-bound tracks (mode 2; LLP 1057.003 D5, LLP 1076).
 */
internal class Layers(
    /** A layer's drawing recorded again: its node, ops, origin, path memo, and the scale its node is drawn at. */
    private val record: (RenderNode, IntArray, Float, Float, PathMemo, Float) -> Unit,
    /** A font by its key in the stream (op 10/41), for a text layer recorded again from its kept runs. */
    private val font: (Int) -> android.graphics.fonts.Font? = { null },
) {
    /** A recoloured text layer's glyph run, read once from its ops: recorded again each frame of a colour transition
     * without walking the stream (the matrix, ids and positions as the Canvas takes them). */
    private class Run(val values: FloatArray, val font: android.graphics.fonts.Font, val size: Float, val skew: Float,
                      val ids: IntArray, val positions: FloatArray, val colorAt: Int) {
        val matrix = Matrix()
        var ox = Float.NaN; var oy = Float.NaN
    }
    private val runPaint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)

    private class Easing(val kind: Int, val p: FloatArray)

    /** A scroller that scroll-bound tracks follow, while one does. Per axis ([Track.axis]: 0 down, 1 across), in
     * points: [now], where its layers last showed it; [stream], where the last stream the reader took had it; and
     * [painted], where the last paint drew it, which a move's translation of its group counts from. [known]: a paint, a
     * track or [Scrolling] said where it is on that axis. exact2 sends a layer's tracks again only when they change,
     * and its scroller's moving does not change them: a paint says where it drew the scroller ([repainted]). */
    private class ScrollerState(val id: Int) {
        /** [id] boxed once, for [ScrollSource]: a HashMap's lookup by an Int boxes every id over 127. */
        val key: Int? = id
        val layers = ArrayList<Layer>(4)
        val now = DoubleArray(2)
        val stream = FloatArray(2)
        val painted = FloatArray(2)
        /** Claim displacement in points per axis (0 when unclaimed), so [painted] and [stream] compare on the same
         * coordinate space as group translations while [stream] and [now] stay logical for timeline sampling. */
        val claim = FloatArray(2)
        val known = BooleanArray(2)
        /** [now] was set without its layers sampled there (a paint or a track placed it): every layer again at the next
         * sample, though its offset may not move then. */
        var stale = false
    }

    private class Track(
        val prop: Int, val start: Double, val mode: Int, val hold: Double, val delay: Double, val duration: Double,
        val iterations: Double, val direction: Int, val fill: Int, val easing: Easing?,
        val offsets: DoubleArray, val values: FloatArray, val easings: Array<Easing?>,
        val scrollerViewId: Int = 0, val axis: Int = 0,
        val rangeA: Double = 0.0, val rangeB: Double = 0.0, val initialOffset: Double = 0.0,
    ) {
        /** The scroller it follows (mode 2), once its layer follows it. */
        var scroller: ScrollerState? = null
        /** Cached scroll-track contribution at [cachedOffset] (NaN until sampled), reused on clock ticks. */
        var cachedOffset = Double.NaN
        var cachedValue = Float.NaN
        val active = if (duration == 0.0 || iterations == 0.0) 0.0 else duration * iterations
        val end = Math.max(delay + active, 0.0)

        /** Whether it still changes after local time [t] (an endless or unfinished clock track). */
        fun live(t: Double) = mode == MODE_CLOCK && t < end

        /** Local time for a scroll-bound track at scroll offset [at] (points), matching motion/src/engine/timeline.rs. */
        fun scrollLocal(at: Double): Double {
            if (!end.isFinite()) return Math.max(delay, 0.0)
            val p = if (rangeA != rangeB) (at - rangeA) / (rangeB - rangeA) else if (at < rangeA) -1.0 else 1.0
            return p * end
        }

        /** Its value at local time [t], or NaN when it has no effect then (not a `Float?`: that is a boxed Float a
         * track a frame). */
        fun sample(t: Double): Float {
            if (t.isNaN()) return Float.NaN
            val before = Math.max(Math.min(delay, end), 0.0)
            val after = Math.max(Math.min(delay + active, end), 0.0)
            val phase = if (t < before) 0 else if (t >= after) 2 else 1
            val a = when (phase) {
                0 -> { if (fill and 2 == 0) return Float.NaN; Math.max(t - delay, 0.0) }
                1 -> t - delay
                else -> { if (fill and 1 == 0) return Float.NaN; Math.max(Math.min(t - delay, active), 0.0) }
            }
            val overall = if (duration == 0.0) (if (phase == 0) 0.0 else iterations) else a / duration
            var simple = if (overall.isInfinite()) 0.0 else overall % 1.0
            if (simple == 0.0 && phase != 0 && a == active && iterations != 0.0) simple = 1.0
            val iteration = if (phase == 2 && iterations.isInfinite()) Double.POSITIVE_INFINITY
                else if (simple == 1.0) Math.floor(overall) - 1.0 else Math.floor(overall)
            val odd = !iteration.isInfinite() && Math.floorMod(iteration.toLong(), 2L) == 1L
            val forwards = when (direction) { 0 -> true; 1 -> false; 2 -> !odd; else -> odd }
            val beforeFlag = when (phase) { 0 -> forwards; 2 -> !forwards; else -> false }
            val u = if (forwards) simple else 1.0 - simple
            // Colour transitions (props 9..16) carry pre-sampled straight-sRGB stops joined linearly under the track's curve.
            return if (prop in 9..16) valueAt(progress(easing, u, beforeFlag), true, beforeFlag) else valueAt(u, false, beforeFlag)
        }

        private fun valueAt(p: Double, wholeTrack: Boolean, before: Boolean): Float {
            val n = offsets.size
            // At 1, the last of the keyframes there (Web Animations 1, "the effect value of a keyframe effect"), as
            // motion/src/animation.rs's value_from has it.
            if (p >= 1.0 && n >= 2 && offsets[n - 2] >= 1.0) return values[n - 1]
            var start = 0
            for (i in 0 until n) if (offsets[i] <= p && i + 1 < n) start = i
            if (p >= 1.0) start = Math.max(n - 2, 0)
            val end = Math.min(start + 1, n - 1)
            val span = offsets[end] - offsets[start]
            if (span <= 0.0) return if (p >= offsets[end]) values[end] else values[start]
            val local = (p - offsets[start]) / span
            val eased = if (wholeTrack) local else progress(easings[start] ?: easing, local, before)
            return (values[start] + (values[end] - values[start]) * eased).toFloat()
        }
    }

    private class Layer(val node: RenderNode) {
        /** Points → the stream's pixels, and back. */
        val ts = Matrix()
        var px = 0f
        var py = 0f
        val base = FloatArray(8)
        var tracks: Array<Track> = emptyArray()
        /** Its drawing (null before its op 30), to record it again: at a dash phase, in a colour transition's
         * colours, at a pixelated image's scale, or once HWUI let its node's drawing go ([drawn]). HWUI does that to
         * a node that leaves every tree (its rows freed before another drew it), and exact2 sends a drawing only when
         * it changes. [dashAt] is where its dash phase is in it (-1: none). */
        var ops: IntArray? = null
        var nativeIds = IntArray(0)
        var children = IntArray(0)
        var dashAt = -1
        var dashTarget = Float.NaN
        var phase = Float.NaN
        /** A phase its row was out of view for ([rowShows]): recorded once the row shows, though nothing moved. */
        var dashDeferred = false
        /** The row whose recording draws it (0: none, or not known). */
        var row = 0
        /** Its drawing is one filled shape: scaled as it is drawn, with no offscreen surface (there is no text in it
         * to rasterize again at each scale). */
        var flat = false
        /** Its node is over its measured drawing ([place]), not the unbounded fallback. */
        var bounded = false
        /** A layer recorded again in a colour transition's colours (dash word -2): where its glyph runs' colours and
         * its own background's are in [ops], the colours it was recorded with (the transition's targets), and those
         * last recorded. */
        /** Its drawing as runs, when it is nothing but glyph runs under matrices (a text). */
        var runs: Array<Run>? = null
        var glyphColors: IntArray? = null
        /** Each glyph run's own colour, the one it shows without a text colour track. */
        var glyphTargets = IntArray(0)
        var backgroundAt = -1
        var backgroundTarget = 0
        /** Whether a text colour track set every run to [textNow]. */
        var textSampled = false
        var textNow = 0; var backgroundNow = 0
        /** Its path, read once per [ops]. */
        var memo = PathMemo()
        /** Whether it plays a transform (else only its opacity). */
        var turns = false
        /** A transform track ended while the layer stayed alive: write [base] back onto [node] once. */
        var resetTurns = false
        /** [ts]'s values (scaleX, skewX, transX, skewY, scaleY, transY): mapped here, not through JNI arrays. */
        val m = FloatArray(6)
        /** Every clock track ended (or held/scroll-bound) and its values are applied: nothing for the frame loop to sample. */
        var settled = true
        /** Its drawing, base or tracks changed since it was last evaluated: a scroll sample evaluates it, though its
         * scroller did not move, to present it with the stream that changed it. A clock track that plays is not this: the
         * frame loop samples it at its display time. */
        var due = false
        /** What was last set on [node], so an unchanged value is not set again. */
        var alpha = Float.NaN; var pivX = Float.NaN; var pivY = Float.NaN; var tx = Float.NaN; var ty = Float.NaN
        var rot = Float.NaN; var sc = Float.NaN; var scY = Float.NaN
        /** Drawn through a compositing layer while a scale plays ([sample]). */
        var composited = false
        /** It draws a `pixelated` image (op 49 value 2), whose integer enlargement depends on the node's scale: it is
         * recorded again as a scale plays, at [recordedScale], and never through a compositing layer, whose bitmap
         * would be smoothed at the scale. */
        var pixelated = false
        var recordedScale = 1f
        /** Where [node] sits in the stream's pixels: its drawing is recorded that far moved, and its pivot is
         * relative to it. */
        var ox = 0f; var oy = 0f
    }

    private val layers = HashMap<Int, Layer>()
    /** Each row's drawn layers (op 29), so an already-recorded row refills any layer whose display list HWUI discarded. */
    private val byRow = HashMap<Int, HashSet<Int>>()
    /** The scrollers layers follow, by view id: a SparseArray, as a HashMap boxed every id over 127 at each lookup.
     * One no layer follows any more goes, so it costs a scroll nothing. */
    private val scrollers = android.util.SparseArray<ScrollerState>()
    /** Where the last paint drew each scroller's rows ([Native.painted]'s words), or null. */
    private var paintedAt: IntArray? = null
    /** Each moved group's logical offset in points as of the last `SHIFT` since the last paint, and that move's stream
     * and scale (retained so a deferred row materialized after the move starts at its exact logical offset). */
    private var movedAt: IntArray? = null
    private var movedStream: IntBuffer? = null
    private var movedScale = 0f
    /** Each scroller's last [Native.driven] statement since the last paint that no later statement of it superseded,
     * at the offset each later move has it: its offset, drawn pixel, scale and claim ([DRIVEN_WORDS]; a NaN offset:
     * superseded). Kept while no layer follows the scroller, so a deferred row made later starts at exact2's exact
     * logical offset. */
    private val drivenAt = android.util.SparseArray<FloatArray>()
    /** Layers a stream's tracks took off every scroller: presented at the next [sampleScrolls], with that stream, as a
     * layer that follows one is, not a frame later. */
    private val unbound = ArrayList<Layer>()
    /** While a move's tracks are taken ([inMove]): the move, and the scale of its translations. */
    @PublishedApi internal var moving: IntBuffer? = null
    @PublishedApi internal var movingScale = 0f
    /** [ScrollSource]'s answer for one scroller. */
    private val scrollAt = ScrollAt()
    private val measured = android.graphics.RectF()
    private val placed = android.graphics.Rect()
    private val structure = Structure()
    private val freeing = ArrayList<Int>()
    /** CLOCK_MONOTONIC (System.nanoTime) at the engine's zero. */
    private var origin = 0L
    private val v = FloatArray(18)

    /** Layer [id]'s node, made on first sight (an op 29 before its op 30 in the same stream). */
    fun node(id: Int): RenderNode = layers.getOrPut(id) {
        snapshot = null
        Layer(RenderNode("exact layer").apply { setPosition(0, 0, 1 shl 14, 1 shl 14); setClipToBounds(false) })
    }.node

    /** Layers whose drawing HWUI let go, met ([drawn]) while another was being recorded again: [record]'s Player
     * replays one drawing at a time, so they wait for it to end. */
    private val lost = ArrayList<Layer>()
    private var recording = false

    /** Layer [id]'s node as a row's recording draws it (op 29). One whose drawing HWUI let go is recorded again from
     * its kept ops, as a slot's is ([Slots.refill]): drawn by reference, the node holds it by the time HWUI renders. */
    fun drawn(id: Int): RenderNode? {
        val l = layers[id] ?: return null
        val ops = l.ops
        if (ops != null && !l.node.hasDisplayList()) { if (recording) lost.add(l) else again(l, ops) }
        return l.node
    }

    /** [l]'s drawing recorded again from its kept ops, then each layer that recording met without its own. */
    private fun again(l: Layer, ops: IntArray) {
        recording = true
        try {
            recordingRow = l.row
            record(l.node, ops, l.ox, l.oy, l.memo, l.recordedScale)
            while (lost.isNotEmpty()) {
                val next = lost.removeAt(0)
                val kept = next.ops
                if (kept != null && !next.node.hasDisplayList()) {
                    recordingRow = next.row
                    record(next.node, kept, next.ox, next.oy, next.memo, next.recordedScale)
                }
            }
        } finally { recording = false; recordingRow = 0; lost.clear() }
    }

    /** The owning row id of the layer currently passed to [record], or 0 for page-owned layers. */
    var recordingRow = 0
        private set
    /** Number of times a scroll-bound track was sampled (read by unit tests). */
    internal var scrollSamples = 0
        private set

    /** Layer [id]'s drawing is one filled shape ([Layer.flat]): scaled as drawn with no offscreen surface (a chart's
     * pulse ring in every row; flatalpha=0 to compare). Overlapping-rendering stays off on the RenderNode: turning it
     * on gave every fading layer an offscreen surface its own size (xheavy: 10 GB of graphics memory in bursts). */
    fun flat(id: Int, flat: Boolean) { layers[id]?.flat = flat }

    /** As [row] is drawn: each layer it draws (and any nested layer) whose drawing HWUI let go is recorded again from
     * its kept ops, and [eachLayer] runs for every layer reached so its slots refill too. */
    fun refill(row: Int, eachLayer: (Int) -> Unit = {}) {
        for (id in byRow[row] ?: return) refillLayer(id, eachLayer)
    }

    private fun refillLayer(id: Int, eachLayer: (Int) -> Unit) {
        val l = layers[id] ?: return
        eachLayer(id)
        val ops = l.ops
        if (ops != null && !l.node.hasDisplayList()) { if (recording) lost.add(l) else again(l, ops) }
        for (child in l.children) refillLayer(child, eachLayer)
    }

    /** Layer [id] is drawn by [row]'s recording. */
    fun inRow(id: Int, row: Int) {
        layers[id]?.row = row
        if (row != 0) byRow.getOrPut(row) { HashSet(4) }.add(id)
    }

    /** [row] is gone: drop its layer references. */
    fun rowGone(row: Int) { byRow.remove(row) }

    fun row(id: Int): Int = layers[id]?.row ?: 0

    /** Native nodes in a kept drawing still belong to each row that draws it, including through nested layers. */
    fun natives(id: Int, visit: (Int, Int) -> Unit) {
        val l = layers[id] ?: return
        for (native in l.nativeIds) visit(id, native)
        for (child in l.children) natives(child, visit)
    }

    /** Whether a row is near enough the view to show (null: every one is). A dash that plays in a row far out of
     * view is not recorded again each frame: once when the row comes near, and once when it ends. A fling carries
     * rows through the view in a fraction of their draw-in (crypto at 24k dp/s: ~225 rows drawing in at once, 13 of
     * them in view), and recording every one's line each frame was a third of the main thread there. */
    /** Not a function type: `(Int) -> Boolean` boxes the row and the answer at every call. */
    fun interface RowShows { fun shows(row: Int): Boolean }
    /** Where the reader has a scroller, per axis ([Track.axis]: 0 down, 1 across). With [live], [Scrolling] has it, in
     * points: where it is now ([shown]) and where the last stream the reader took had it ([own]); and [drawn], where the
     * last paint drew it, in device pixels (NaN until a statement says). Otherwise: its group's translation in the last
     * stream, in that stream's device pixels ([shown]), and how far the reader's own scrolls of it that no stream
     * includes yet take it, in points ([own]). */
    class ScrollAt {
        var live = false
        var replayed = false
        val shown = FloatArray(2)
        val own = FloatArray(2)
        val drawn = FloatArray(2)
        val claim = FloatArray(2)
        internal val stream = FloatArray(2)
        internal val painted = FloatArray(2)
        internal val streamClaim = FloatArray(2)
        internal val known = BooleanArray(2)

        /** A scroller the reader does not have: its group translated ([x], [y]) px, and ([pendingX], [pendingY]) points
         * of the reader's own. */
        fun group(x: Float, y: Float, pendingX: Float, pendingY: Float) {
            live = false
            replayed = false
            shown[0] = y
            shown[1] = x
            own[0] = pendingY
            own[1] = pendingX
        }

        /** A scroller the reader does not have: its group translated ([x], [y]) px, with its pending moves already
         * replayed per owner step into exact logical offsets ([atX], [atY]) points. */
        fun groupAt(x: Float, y: Float, atX: Float, atY: Float) {
            live = false
            replayed = true
            shown[0] = y
            shown[1] = x
            own[0] = atY
            own[1] = atX
        }

        /** The acknowledged logical offset on [axis] in points before pending moves, matching [sample]'s fallback
         * when [shownPx] differs from the painter's pixel of [stream]. */
        fun base(axis: Int, shownPx: Float, scale: Float): Float {
            if (!known[axis]) return 0f
            val p = paintedPixel(painted[axis] * scale)
            return if (p - paintedPixel((stream[axis] + streamClaim[axis]) * scale) != shownPx) {
                (p - shownPx) / scale - streamClaim[axis]
            } else {
                stream[axis]
            }
        }
    }
    /** Where scroller [id] is (boxed once per scroller, so a lookup by it boxes nothing), into `at`. */
    fun interface ScrollSource { fun at(id: Int?, at: ScrollAt) }
    var rowShows: RowShows? = null
    var origins: PaintedOrigins? = null

    /** Layer [id]'s node over its measured drawing when [bounds] is non-null, else over everything, unclipped. */
    fun place(id: Int, b: IntBuffer, from: Int, to: Int, bounds: Bounds?) {
        if (bounds != null && bounds.measure(b, from, to, measured)) {
            measured.roundOut(placed); place(id, placed)
        } else place(id, null)
    }

    /** Layer [id]'s node over [r] (the stream's pixels), clipped to it, or (null) over everything, unclipped. */
    fun place(id: Int, r: android.graphics.Rect?) {
        val l = layers[id] ?: return
        if ((r != null) != l.bounded || r != null && (r.left != l.node.left || r.top != l.node.top ||
            r.right != l.node.right || r.bottom != l.node.bottom)) origins?.moved(l.node)
        if (r == null) { l.node.setPosition(0, 0, 1 shl 14, 1 shl 14); l.node.setClipToBounds(false); l.ox = 0f; l.oy = 0f }
        else { l.node.setPosition(r); l.node.setClipToBounds(true); l.ox = r.left.toFloat(); l.oy = r.top.toFloat() }
        l.bounded = r != null
        l.pivX = Float.NaN; l.pivY = Float.NaN
    }

    /** Layer [id]'s origin in the stream's pixels (see [place]). */
    fun originX(id: Int) = layers[id]?.ox ?: 0f
    fun originY(id: Int) = layers[id]?.oy ?: 0f

    /** A shared source through the layer as it is displayed, in stream coordinates. */
    fun mapShared(id: Int, rect: android.graphics.RectF) {
        val layer = layers[id] ?: return
        val matrix = Matrix()
        layer.node.getMatrix(matrix)
        rect.offset(-layer.ox, -layer.oy)
        matrix.mapRect(rect)
        rect.offset(layer.ox, layer.oy)
    }

    fun sharedOpacity(id: Int): Float = layers[id]?.node?.alpha ?: 1f

    /** A snapshot for the worker: one shared by every row recorded until a layer comes or goes (a fast fling records
     * many rows a frame, and copying the map for each cost the main thread ~2%). */
    private var snapshot: Map<Int, RenderNode>? = null
    fun nodes(): Map<Int, RenderNode> = snapshot ?: layers.mapValues { it.value.node }.also { snapshot = it }

    /** Op 30 at [at] (after id and len, [len] words): the header, then the drawing. */
    fun set(id: Int, b: IntBuffer, at: Int, len: Int) {
        node(id)
        val l = layers[id]!!
        // Local functions, not lambdas: a `(Int) -> Float` boxes its argument and its result at every call.
        fun f(k: Int) = java.lang.Float.intBitsToFloat(b.get(at + k))
        l.ts.setValues(floatArrayOf(f(0), f(2), f(4), f(1), f(3), f(5), 0f, 0f, 1f))
        l.m[0] = f(0); l.m[1] = f(2); l.m[2] = f(4); l.m[3] = f(1); l.m[4] = f(3); l.m[5] = f(5)
        l.px = f(6); l.py = f(7)
        for (k in 0 until 8) l.base[k] = f(8 + k)
        val dash = b.get(at + 16)
        val recolored = dash == -2
        // Only a word of the drawing: [sample] writes the phase there.
        l.dashAt = if (dash in 0 until len - HEADER_WORDS) dash else -1
        contents(l, b, at + HEADER_WORDS, at + len)
        l.recordedScale = 1f
        l.ops = b.copyRange(at + HEADER_WORDS, len - HEADER_WORDS)
        l.glyphColors = null; l.backgroundAt = -1; l.runs = null; l.textSampled = false
        if (recolored) colors(l)
        l.memo = PathMemo()
        l.dashTarget = if (l.dashAt >= 0) java.lang.Float.intBitsToFloat(l.ops!![l.dashAt]) else Float.NaN
        l.phase = l.dashTarget
        l.dashDeferred = false
        val hadTransform = !l.tx.isNaN()
        val baseTurns = l.base[0] != 0f || l.base[1] != 0f || l.base[2] != 1f || l.base[3] != 0f || l.base[7] != 1f
        if ((hadTransform || baseTurns) && !l.turns) l.resetTurns = true
        val needsAlphaSync = if (l.alpha.isNaN()) l.base[4] != 1f else l.alpha != l.base[4]
        val needsSync = !l.settled || l.tracks.isNotEmpty() || l.resetTurns || hadTransform || needsAlphaSync || l.composited
        l.settled = !needsSync
        l.due = needsSync
    }

    private fun contents(l: Layer, b: IntBuffer, from: Int, to: Int) {
        val natives = ArrayList<Int>()
        val children = ArrayList<Int>()
        l.pixelated = false
        var i = from
        while (i < to) {
            when (b.get(i)) {
                28 -> natives.add(b.get(i + 1))
                29 -> children.add(b.get(i + 1))
                49 -> if (b.get(i + 1) == 2) l.pixelated = true
            }
            i = structure.end(b, i)
        }
        l.nativeIds = natives.toIntArray()
        l.children = children.toIntArray()
    }

    /** Where a recoloured layer's colours are: every glyph run's (op 9), and the first rounded rect's (op 2, the
     * box's own background). The walk stops at an op it does not know (the colours after it stay the targets). */
    private fun colors(l: Layer) {
        val ops = l.ops ?: return
        val glyphs = ArrayList<Int>()
        val runs = ArrayList<Run>()
        var plain = true
        var values: FloatArray? = null
        fun fl(k: Int) = java.lang.Float.intBitsToFloat(ops[k])
        structure.walkColorLayer(ops) { i ->
            if (ops[i] != 1 && ops[i] != 9) plain = false
            when (ops[i]) {
                1 -> {
                    // As Player's op 1 sets them (scaleX, skewX, transX, skewY, scaleY, transY).
                    values = floatArrayOf(fl(i + 1), fl(i + 3), fl(i + 5), fl(i + 2), fl(i + 4), fl(i + 6), 0f, 0f, 1f)
                }
                2 -> if (l.backgroundAt < 0) {
                    l.backgroundAt = i + 1
                    l.backgroundTarget = ops[i + 1]
                    l.backgroundNow = ops[i + 1]
                }
                9 -> {
                    glyphs.add(i + 3)
                    val n = ops[i + 5]; val face = font(ops[i + 1]); val m = values
                    if (face == null || m == null) plain = false
                    else if (n > 0) runs.add(Run(m, face, fl(i + 2), fl(i + 4), IntArray(n) { ops[i + 6 + 3 * it] },
                        FloatArray(2 * n) { fl(i + 6 + 3 * (it / 2) + 1 + it % 2) }, i + 3))
                }
            }
        }
        if (glyphs.isNotEmpty()) { l.glyphColors = glyphs.toIntArray(); l.glyphTargets = IntArray(glyphs.size) { ops[glyphs[it]] } }
        l.runs = if (plain && runs.isNotEmpty()) runs.toTypedArray() else null
    }

    /** [l]'s runs again in their colours in [ops]: what Player draws for them, without the walk. */
    private fun recolor(l: Layer, runs: Array<Run>, ops: IntArray) {
        val c = l.node.beginRecording()
        for (r in runs) {
            runPaint.color = ops[r.colorAt]
            if (r.ox != l.ox || r.oy != l.oy) { r.ox = l.ox; r.oy = l.oy; r.matrix.setValues(r.values); r.matrix.postTranslate(-l.ox, -l.oy) }
            c.setMatrix(r.matrix)
            runPaint.textSize = r.size; runPaint.textSkewX = r.skew
            if (android.os.Build.VERSION.SDK_INT >= 31) c.drawGlyphs(r.ids, 0, r.positions, 0, r.ids.size, r.font, runPaint)
            else LegacyGlyphs.draw(c, r.ids, r.positions, r.ids.size, r.font, runPaint, r.matrix)
        }
        l.node.endRecording()
    }

    private fun sampled(at: Int) = !(v[at].isNaN() || v[at + 1].isNaN() || v[at + 2].isNaN() || v[at + 3].isNaN())

    /** Straight channels 0-255 at [at] in [v] (red, green, blue, alpha) as ARGB, or [target] when none is sampled. */
    private fun argb(at: Int, target: Int): Int {
        if (!sampled(at)) return target
        fun c(k: Int) = Math.round(v[at + k]).coerceIn(0, 255)
        return (c(3) shl 24) or (c(0) shl 16) or (c(1) shl 8) or c(2)
    }

    /** Scroller [id]'s state, seeded from the last paint, any later `SHIFT`, and any later [Native.driven] statement. */
    private fun scroller(id: Int): ScrollerState {
        scrollers.get(id)?.let { return it }
        val s = ScrollerState(id)
        scrollers.put(id, s)
        painted(s)
        moved(s)
        drivenAt.get(id)?.let { w -> if (!w[0].isNaN()) applyTold(s, 0, w[0], w[1], w[2], w[3]) }
        return s
    }

    /** Where the last paint drew [s]'s rows, for both axes, if it drew them: whether it did. */
    private fun painted(s: ScrollerState): Boolean {
        val w = paintedAt ?: return false
        require(w.size % 3 == 0) { "a paint's ${w.size} words of scrollers" }
        for (k in w.indices step 3) {
            if (w[k] != s.id) continue
            val x = java.lang.Float.intBitsToFloat(w[k + 1]); val y = java.lang.Float.intBitsToFloat(w[k + 2])
            require(x.isFinite() && y.isFinite()) { "scroller ${s.id} painted at ($x, $y)" }
            place(s, 0, y, y, 0f)
            place(s, 1, x, x, 0f)
            return true
        }
        return false
    }

    /** Where the last `SHIFT` since the last paint moved [s] in logical points, keeping where the last paint drew it. */
    private fun moved(s: ScrollerState) {
        val w = movedAt ?: return
        require(w.size % 3 == 0) { "a move's ${w.size} words of scrollers" }
        for (k in w.indices step 3) {
            if (w[k] != s.id) continue
            val x = java.lang.Float.intBitsToFloat(w[k + 1]); val y = java.lang.Float.intBitsToFloat(w[k + 2])
            require(x.isFinite() && y.isFinite()) { "scroller ${s.id} moved to ($x, $y)" }
            applyMoveOffset(s, 0, y, movedStream, movedScale)
            applyMoveOffset(s, 1, x, movedStream, movedScale)
            return
        }
    }

    private fun applyMoveOffset(s: ScrollerState, axis: Int, offset: Float, stream: IntBuffer?, scale: Float) {
        if (!s.known[axis]) {
            val drawn = if (stream != null && scale > 0f) {
                moveTranslationOrNull(stream, s.id, axis)?.let { tx ->
                    (paintedPixel((offset + s.claim[axis]) * scale) + tx) / scale
                } ?: offset
            } else offset
            s.painted[axis] = drawn
        }
        s.stream[axis] = offset
        s.known[axis] = true
    }

    /** [l] follows [t]'s scroller. A track a stream carries states where that stream has the scroller. A waiting row's,
     * [replayed] as the row is made, came with an earlier stream: it says where the scroller is only if nothing else
     * has (no paint, move, or driver statement placed the scroller). */
    private fun follow(l: Layer, t: Track, replayed: Boolean) {
        val s = scroller(t.scrollerViewId)
        t.scroller = s
        if (!s.layers.contains(l)) s.layers.add(l)
        val offset = t.initialOffset.toFloat()
        if (!replayed) state(s, t.axis, offset) else if (!s.known[t.axis]) place(s, t.axis, offset, offset, 0f)
    }

    private fun unfollow(l: Layer, s: ScrollerState) {
        if (s.layers.remove(l) && s.layers.isEmpty()) scrollers.remove(s.id)
    }

    /** Scroller [s] is at [offset] points on [axis] in the stream being taken, for every track that follows it. A
     * paint drew it there. A move ([moving]) translated its group from where the last paint drew it: the move's
     * translation back from [offset]'s pixel. Where the reader has it painted on that pixel, it keeps the sub-pixel it
     * has; elsewhere a paint moved it without the reader knowing, and that pixel is where. */
    private fun state(s: ScrollerState, axis: Int, offset: Float) {
        val m = moving ?: return place(s, axis, offset, offset, 0f)
        val drawn = paintedPixel((offset + s.claim[axis]) * movingScale) + moveTranslation(m, s.id, axis)
        val kept = s.known[axis] && paintedPixel(s.painted[axis] * movingScale) == drawn
        place(s, axis, offset, if (kept) s.painted[axis] else drawn / movingScale, s.claim[axis])
    }

    private fun place(s: ScrollerState, axis: Int, offset: Float, painted: Float, claim: Float) {
        s.stream[axis] = offset
        s.painted[axis] = painted
        s.claim[axis] = claim
        s.now[axis] = offset.toDouble()
        s.known[axis] = true
        s.stale = true
    }

    /** Scroller [id]'s translation on [axis] in device pixels in move [m], or null if [m] does not place [id]. */
    private fun moveTranslationOrNull(m: IntBuffer, id: Int, axis: Int): Float? {
        val end = 2 + 3 * m.get(1)
        require(end <= m.limit()) { "move of ${m.get(1)} scrollers past its ${m.limit()} words" }
        for (at in 2 until end step 3) if (m.get(at) == id) return java.lang.Float.intBitsToFloat(m.get(at + 2 - axis))
        return null
    }

    /** Scroller [id]'s translation on [axis] in device pixels in move [m]. */
    private fun moveTranslation(m: IntBuffer, id: Int, axis: Int): Float =
        moveTranslationOrNull(m, id, axis)
            ?: throw IllegalArgumentException("a move's scroll-bound track follows scroller $id, which the move does not place")

    /** Op 31: layer [id]'s tracks, [len] words at [at]; [replayed]: a waiting row's, as it is made. */
    fun tracks(id: Int, b: IntBuffer, at: Int, len: Int, replayed: Boolean = false) {
        val l = layers[id] ?: return
        val wasPending = !l.settled
        val old = l.tracks
        val hadTracks = old.isNotEmpty()
        val hadTurns = l.turns || l.resetTurns
        l.tracks = parse(b, at, len)
        for (t in l.tracks) if (t.mode == MODE_SCROLL) follow(l, t, replayed)
        for (t in l.tracks) if (t.mode == MODE_SCROLL) sampleScroll(t)
        for (t in old) t.scroller?.let { s -> if (l.tracks.none { it.scroller === s }) unfollow(l, s) }
        // Only while it follows no scroller, and once: [flush] takes a freed layer out with one removal.
        if (l.tracks.any { it.scroller != null }) unbound.remove(l)
        else if (old.any { it.scroller != null } && !unbound.contains(l)) unbound.add(l)
        l.turns = l.tracks.any { it.prop in 1..5 || it.prop == 7 || it.prop == 8 || it.prop == 17 }
        l.resetTurns = hadTurns && !l.turns
        l.settled = l.tracks.isEmpty() && !hadTracks && !wasPending && !l.resetTurns
        l.due = !l.settled
    }

    /** Op 31's tracks, [len] words at [at]. */
    private fun parse(b: IntBuffer, at: Int, len: Int): Array<Track> {
        val out = ArrayList<Track>()
        var i = at
        fun f(k: Int) = java.lang.Float.intBitsToFloat(b.get(k)).toDouble()
        fun d(k: Int) =
            java.lang.Double.longBitsToDouble((b.get(k).toLong() and 0xffffffffL) or (b.get(k + 1).toLong() shl 32))
        fun easing(): Easing? {
            val kind = b.get(i++)
            return when (kind) {
                1 -> Easing(1, FloatArray(4) { f(i + it).toFloat() }).also { i += 4 }
                2 -> Easing(2, floatArrayOf(b.get(i).toFloat(), b.get(i + 1).toFloat())).also { i += 2 }
                3 -> { val n = b.get(i++); Easing(3, FloatArray(2 * n) { f(i + it).toFloat() }).also { i += 2 * n } }
                else -> null
            }
        }
        while (i < at + len) {
            val prop = b.get(i); val start = f(i + 1); val mode = b.get(i + 2); val hold = f(i + 3)
            val delay = f(i + 4); val duration = f(i + 5); val iterations = f(i + 6)
            val direction = b.get(i + 7); val fill = b.get(i + 8)
            i += 9
            require(mode in MODE_CLOCK..MODE_SCROLL) { "unknown track mode $mode" }
            var scrollerViewId = 0; var axis = 0
            var rangeA = 0.0; var rangeB = 0.0; var initialOffset = 0.0
            if (mode == MODE_SCROLL) {
                // The range's ends as exact2 places them, in doubles (low word first): rounded to floats, a range under
                // a float's step apart at a large offset would be one offset, a step where exact2 has a slope.
                scrollerViewId = b.get(i); axis = b.get(i + 1)
                rangeA = d(i + 2); rangeB = d(i + 4); initialOffset = f(i + 6)
                i += 7
                require(axis == 0 || axis == 1) { "invalid scroll track axis $axis" }
                require(rangeB >= rangeA) { "scroll track rangeB ($rangeB) < rangeA ($rangeA)" }
                require(initialOffset.isFinite()) { "scroll track initial offset $initialOffset is not finite" }
            }
            val e = easing()
            val n = b.get(i++)
            val offsets = DoubleArray(n); val values = FloatArray(n); val easings = arrayOfNulls<Easing>(n)
            for (k in 0 until n) { offsets[k] = f(i); values[k] = f(i + 1).toFloat(); i += 2; easings[k] = easing() }
            out.add(Track(prop, start, mode, hold, delay, duration, iterations, direction, fill, e, offsets, values, easings,
                scrollerViewId, axis, rangeA, rangeB, initialOffset))
        }
        return out.toTypedArray()
    }

    /** Op 34: layer [id]'s base values updated without re-recording its drawing. */
    fun base(id: Int, b: IntBuffer, at: Int) {
        val l = layers[id] ?: return
        for (k in 0 until 8) l.base[k] = java.lang.Float.intBitsToFloat(b.get(at + k))
        val hadTransform = !l.tx.isNaN()
        val baseTurns = l.base[0] != 0f || l.base[1] != 0f || l.base[2] != 1f || l.base[3] != 0f || l.base[7] != 1f
        if ((hadTransform || baseTurns) && !l.turns) l.resetTurns = true
        val needsAlphaSync = if (l.alpha.isNaN()) l.base[4] != 1f else l.alpha != l.base[4]
        if (!l.settled || l.tracks.isNotEmpty() || l.resetTurns || hadTransform || needsAlphaSync || l.composited) {
            l.settled = false
            l.due = true
        }
    }

    /** Op 32: freed with the next stream (a row recorded before may still draw it this frame). It follows its scrollers
     * no more from now: a paint that frees it does not carry its tracks again, so where they say a scroller is no longer
     * holds. */
    fun free(id: Int) {
        freeing.add(id)
        layers[id]?.let { l -> for (t in l.tracks) t.scroller?.let { unfollow(l, it) } }
    }

    /** The layers freed in the last stream go, each told to [freed]. */
    fun flush(freed: (Int) -> Unit) {
        for (id in freeing) {
            val l = layers.remove(id) ?: continue
            for (t in l.tracks) t.scroller?.let { unfollow(l, it) }
            unbound.remove(l)
            check(!unbound.contains(l)) { "freed layer $id still owed a scroll sample" }
            l.node.discardDisplayList()
            snapshot = null
            freed(id)
        }
        freeing.clear()
    }

    /** Op 33. */
    fun clock(lo: Int, hi: Int) { origin = (hi.toLong() shl 32) or (lo.toLong() and 0xffffffffL) }

    /** Whether a playing clock track starts after display time [nanos] (it began after that frame's vsync). */
    fun startsAfter(nanos: Long): Boolean {
        val now = (nanos - origin) / 1e9
        for (l in layers.values) if (!l.settled) for (t in l.tracks) if (t.mode == MODE_CLOCK && t.start > now) return true
        return false
    }

    /** Sampled contribution of scroll track [t] at its scroller's current offset, recomputed only when the binding or
     * offset changes. */
    private fun sampleScroll(t: Track): Float {
        val offset = checkNotNull(t.scroller) { "scroll track unbound from scroller ${t.scrollerViewId}" }.now[t.axis]
        if (offset != t.cachedOffset) {
            scrollSamples++
            t.cachedValue = t.sample(t.scrollLocal(offset))
            t.cachedOffset = offset
        }
        return t.cachedValue
    }

    /** Evaluate [l] at engine time [now]; bitmask bit 0 = clock-live, bit 1 = visually changed. */
    private fun evaluate(l: Layer, now: Double): Int {
        l.due = false
        var live = false
        var scaling = false
        var scrollDriven = false
        var changed = false
        for (k in 0 until 6) v[k] = l.base[k]
        for (k in 6 until 17) v[k] = Float.NaN
        v[17] = l.base[7]
        // CSS's composite order: a later animation wins for a property both animate.
        for (t in l.tracks) {
            val x = when (t.mode) {
                MODE_HELD -> t.sample(t.hold)
                MODE_SCROLL -> { scrollDriven = true; sampleScroll(t) }
                else -> {
                    val local = now - t.start
                    if (t.live(local)) { live = true; if (t.prop == 3 || t.prop == 17) scaling = true }
                    t.sample(local)
                }
            }
            if (x.isNaN()) continue
            when (t.prop) { 0 -> v[4] = x; 1 -> v[0] = x; 2 -> v[1] = x; 3 -> v[2] = x; 4 -> v[3] = x; 5 -> v[5] = x; in 6..17 -> v[t.prop] = x }
        }
        if (!live) l.settled = true
        val alpha = v[4].coerceIn(0f, 1f)
        if (alpha != l.alpha) { l.alpha = alpha; l.node.alpha = alpha; changed = true }
        // A dash offset: the path again with the phase (author units × path units per unit), when it moved.
        val ops = l.ops
        l.dashDeferred = false
        if (ops != null && l.dashAt >= 0) {
            val phase = if (v[6].isNaN()) l.dashTarget else v[6] * l.base[6]
            if (!phase.isNaN() && phase != l.phase) {
                if (!(live || scrollDriven) || shows(l)) {
                    l.phase = phase
                    ops[l.dashAt] = java.lang.Float.floatToRawIntBits(phase)
                    again(l, ops)
                    changed = true
                } else l.dashDeferred = true
            }
        }
        // A colour transition: the layer again in this frame's colour (the targets once it ended, each run its
        // own), when it changed.
        if (ops != null && (l.glyphColors != null || l.backgroundAt >= 0)) {
            val textSampled = sampled(9)
            val text = argb(9, 0); val background = argb(13, l.backgroundTarget)
            if (textSampled != l.textSampled || textSampled && text != l.textNow || background != l.backgroundNow) {
                l.textSampled = textSampled; l.textNow = text; l.backgroundNow = background
                l.glyphColors?.let { at -> for (k in at.indices) ops[at[k]] = if (textSampled) text else l.glyphTargets[k] }
                if (l.backgroundAt >= 0) ops[l.backgroundAt] = background
                val runs = l.runs
                if (runs != null) recolor(l, runs, ops) else again(l, ops)
                changed = true
            }
        }
        if (l.turns || l.resetTurns) {
            l.resetTurns = false
            // In points about the pivot: translate, rotate, scale (a radius as a scale). Into the stream's pixels
            // through the layer's matrix: the pivot mapped, the translation as a vector; rotation and scale
            // carry over unchanged when that matrix is a similarity (no skew, one scale) that, under an uneven
            // scale, does not turn. The lowering keeps every other case with the engine (`lower_playable.rs`).
            val radiusScale = if (l.base[5] > 0f) v[5] / l.base[5] else 1f
            val s = v[2] * radiusScale
            val sy = v[17] * radiusScale
            val m = l.m
            val px = m[0] * l.px + m[1] * l.py + m[2]
            val py = m[3] * l.px + m[4] * l.py + m[5]
            // A circle's centre moves its drawing from where it was recorded (the pivot).
            val dx = v[0] + (if (v[7].isNaN()) 0f else v[7] - l.px)
            val dy = v[1] + (if (v[8].isNaN()) 0f else v[8] - l.py)
            val tx = m[0] * dx + m[1] * dy
            val ty = m[3] * dx + m[4] * dy
            val moved = px != l.pivX || py != l.pivY || tx != l.tx || ty != l.ty || v[3] != l.rot || s != l.sc || sy != l.scY
            if (moved) { origins?.moved(l.node); changed = true }
            if (px != l.pivX || py != l.pivY) { l.pivX = px; l.pivY = py; l.node.pivotX = px - l.ox; l.node.pivotY = py - l.oy }
            if (tx != l.tx || ty != l.ty) { l.tx = tx; l.ty = ty; l.node.translationX = tx; l.node.translationY = ty }
            if (v[3] != l.rot) { l.rot = v[3]; l.node.rotationZ = v[3] }
            if (s != l.sc) { l.sc = s; l.node.scaleX = s }
            if (sy != l.scY) { l.scY = sy; l.node.scaleY = sy }
            val samplingScale = maxOf(kotlin.math.abs(s), kotlin.math.abs(sy))
            if (l.pixelated && ops != null && samplingScale != l.recordedScale) { l.recordedScale = samplingScale; again(l, ops); changed = true }
        }
        // While a scale plays, the layer is drawn once into an offscreen layer and that layer scaled: drawn
        // straight, its text was rasterized again at every scale (a dialog's 0.9 -> 1 entrance left ~5 MB of glyph
        // images in Skia's caches). The layer goes when the scale settles. Not for a layer whose drawing could not
        // be bounded (it holds another layer): its node is 16384 px square, and an offscreen layer that size cost
        // a Vulkan allocation of over 400 ms at each start (Expo Services' login mark, LLP 1115.003).
        val offscreen = scaling && !l.flat && l.bounded && !l.pixelated
        if (offscreen != l.composited) { l.composited = offscreen; l.node.setUseCompositingLayer(offscreen, null); changed = true }
        return (if (live) EVAL_LIVE else 0) or (if (changed) EVAL_CHANGED else 0)
    }

    private fun shows(l: Layer) = l.row == 0 || rowShows?.shows(l.row) != false

    /** Every layer at display time [nanos]; whether one still moves (wants the next frame). */
    fun sample(nanos: Long): Boolean {
        val now = (nanos - origin) / 1e9
        var moving = false
        for (l in layers.values) {
            if (l.settled) continue
            if (evaluate(l, now) and EVAL_LIVE != 0) moving = true
        }
        return moving
    }

    /** Whether any layer follows a scroller. */
    fun hasScrollTracks() = scrollers.size() > 0

    /** Takes move [stream]'s tracks in [block]. Where one is the first to state a scroller on its axis, the last paint
     * drew the scroller the move's translation of its group (device pixels at [scale]) back from the statement. */
    inline fun inMove(stream: IntBuffer, scale: Float, block: () -> Unit) {
        require(scale > 0f) { "move at scale $scale" }
        moving = stream; movingScale = scale
        try { block() } finally { moving = null; movingScale = 0f }
    }

    /** Scroller [id] is at ([x], [y]) points as [Scrolling] has it, as the last stream had it too: its layers there.
     * Whether one changed. */
    fun scroll(id: Int, x: Float, y: Float, nanos: Long = System.nanoTime()): Boolean {
        val s = scrollers.get(id) ?: return false
        val at = scrollAt
        at.live = true
        at.shown[0] = y
        at.shown[1] = x
        at.own[0] = y
        at.own[1] = x
        at.drawn.fill(Float.NaN)
        at.claim[0] = s.claim[0]
        at.claim[1] = s.claim[1]
        return sample(s, at, 1f, nanos)
    }

    /** exact2 took the reader's own scroll of scroller [id] by ([dx], [dy]) device pixels at [scale], clamped to the
     * travel a statement told: where that stream has it is that much farther, exactly, as the group's whole pixels
     * cannot say. */
    fun scrolled(id: Int, dx: Float, dy: Float, scale: Float) {
        require(scale > 0f) { "scroll at scale $scale" }
        val s = scrollers.get(id) ?: return
        if (s.known[0] && dy != 0f) s.stream[0] += dy / scale
        if (s.known[1] && dx != 0f) s.stream[1] += dx / scale
    }

    /** A move (op 22) translated its scrollers' groups from the last paint: fold its exact logical offsets ([offsets],
     * [Native.painted] for the move) or, when absent, its translations at [scale] into each tracked scroller's stream
     * offset, and each kept driver's statement ([movedDriven]), before a later stream in the same drain rebases or adds
     * to it. */
    fun moved(stream: IntBuffer, scale: Float, offsets: IntArray? = null) {
        require(scale > 0f) { "move at scale $scale" }
        if (offsets != null) require(offsets.size % 3 == 0) { "a move's ${offsets.size} words of scrollers" }
        val count = stream.get(1)
        val end = 2 + 3 * count
        require(end <= stream.limit()) { "move of $count scrollers past its ${stream.limit()} words" }
        movedAt = offsets
        movedStream = if (offsets != null) stream else null
        movedScale = if (offsets != null) scale else 0f
        for (k in 0 until drivenAt.size()) movedDriven(drivenAt.keyAt(k), drivenAt.valueAt(k), stream, scale, offsets)
        if (offsets != null) {
            for (k in offsets.indices step 3) {
                val s = scrollers.get(offsets[k]) ?: continue
                val x = java.lang.Float.intBitsToFloat(offsets[k + 1])
                val y = java.lang.Float.intBitsToFloat(offsets[k + 2])
                require(x.isFinite() && y.isFinite()) { "scroller ${s.id} moved to ($x, $y)" }
                applyMoveOffset(s, 0, y, stream, scale)
                applyMoveOffset(s, 1, x, stream, scale)
            }
            return
        }
        for (at in 2 until end step 3) {
            val s = scrollers.get(stream.get(at)) ?: continue
            for (axis in 0..1) {
                if (!s.known[axis]) continue
                val shown = java.lang.Float.intBitsToFloat(stream.get(at + 2 - axis))
                val painted = paintedPixel(s.painted[axis] * scale)
                if (painted - paintedPixel((s.stream[axis] + s.claim[axis]) * scale) != shown) {
                    s.stream[axis] = (painted - shown) / scale - s.claim[axis]
                }
            }
        }
    }

    /** A scroller statement placed scroller [id] at ([pointsX], [pointsY]) points with its rows painted at
     * ([drawnX], [drawnY]) device pixels at [scale] and claim displacement ([claimX], [claimY]) points. */
    fun statedScroller(
        id: Int, pointsX: Float, pointsY: Float, drawnX: Float, drawnY: Float, scale: Float,
        claimX: Float = 0f, claimY: Float = 0f,
    ) {
        superseded(id)
        told(id, 0, pointsY, drawnY, scale, claimY)
        told(id, 1, pointsX, drawnX, scale, claimX)
    }

    /** [Native.driven]'s statement of scroller [id], the feed a driver moves: kept per scroller while no layer follows
     * it, so a deferred row made later starts at exact2's exact logical offset though a driver has moved another feed
     * since. */
    fun driven(id: Int, offset: Float, drawn: Float, scale: Float, claimY: Float = 0f) {
        require(scale > 0f) { "statement at scale $scale" }
        require(offset.isFinite() && drawn.isFinite() && claimY.isFinite()) {
            "scroller $id driven at $offset, drawn at $drawn, claim $claimY"
        }
        val w = drivenAt.get(id) ?: FloatArray(DRIVEN_WORDS).also { drivenAt.put(id, it) }
        w[0] = offset; w[1] = drawn; w[2] = scale; w[3] = claimY
        scrollers.get(id)?.let { applyTold(it, 0, offset, drawn, scale, claimY) }
    }

    /** A later statement says where scroller [id] is: its [driven] statement no longer does. */
    private fun superseded(id: Int) {
        drivenAt.get(id)?.set(0, Float.NaN)
    }

    /** Scroller [id]'s [driven] statement [w] after move [m] at [scale], which repaints nothing, so its drawn pixel,
     * scale and claim stand: at the move's logical offset for [id] in [offsets], or, with none, where the move's
     * translation puts it, keeping the statement's sub-pixel while that is on the translation's pixel ([sample]). */
    private fun movedDriven(id: Int, w: FloatArray, m: IntBuffer, scale: Float, offsets: IntArray?) {
        if (w[0].isNaN()) return
        require(w[2] == scale) { "a move at scale $scale of scroller $id, driven at scale ${w[2]}" }
        if (offsets != null) for (k in offsets.indices step 3) if (offsets[k] == id) {
            w[0] = java.lang.Float.intBitsToFloat(offsets[k + 2])
            return
        }
        for (at in 2 until 2 + 3 * m.get(1) step 3) {
            if (m.get(at) != id) continue
            val shown = java.lang.Float.intBitsToFloat(m.get(at + 2))
            val painted = paintedPixel(w[1])
            if (painted - paintedPixel((w[0] + w[3]) * scale) != shown) w[0] = (painted - shown) / scale - w[3]
            return
        }
    }

    /** exact2 says scroller [id] is at [offset] points on [axis] in the stream just taken, its rows painted at [drawn]
     * device pixels at [scale] with claim displacement [claim] points ([Scrolling]'s statement). */
    fun told(id: Int, axis: Int, offset: Float, drawn: Float, scale: Float, claim: Float = 0f) {
        require(scale > 0f) { "statement at scale $scale" }
        require(offset.isFinite() && drawn.isFinite() && claim.isFinite()) {
            "scroller $id told at $offset, drawn at $drawn, claim $claim"
        }
        val s = scrollers.get(id) ?: return
        applyTold(s, axis, offset, drawn, scale, claim)
    }

    private fun applyTold(s: ScrollerState, axis: Int, offset: Float, drawn: Float, scale: Float, claim: Float) {
        s.stream[axis] = offset
        s.painted[axis] = drawn / scale
        s.claim[axis] = claim
        s.known[axis] = true
    }

    /** [s]'s layers where [at] has it ([scale]: device pixels a point in the last stream). Whether one changed. */
    private fun sample(s: ScrollerState, at: ScrollAt, scale: Float, nanos: Long): Boolean {
        var moved = false
        for (axis in 0..1) {
            val offset = if (at.live) {
                s.stream[axis] = at.own[axis]
                s.known[axis] = true
                if (!at.drawn[axis].isNaN()) s.painted[axis] = at.drawn[axis] / scale
                s.claim[axis] = at.claim[axis]
                at.shown[axis]
            } else {
                if (!s.known[axis]) continue
                // A translation the painter's rounding of the claimed offset gives keeps the logical offset to the
                // sub-pixel: a zero-length range steps where exact2 has it. Any other places it anew, to the pixel.
                val painted = paintedPixel(s.painted[axis] * scale)
                if (painted - paintedPixel((s.stream[axis] + s.claim[axis]) * scale) != at.shown[axis]) {
                    s.stream[axis] = (painted - at.shown[axis]) / scale - s.claim[axis]
                }
                if (at.replayed) at.own[axis] else s.stream[axis] + at.own[axis]
            }
            if (offset.toDouble() != s.now[axis]) { s.now[axis] = offset.toDouble(); moved = true }
        }
        return sampleScroller(s, moved, nanos)
    }

    /** Evaluates [s]'s layers: each one when it [moved] or went stale, else only those still owed ([Layer.due], or
     * with a phase skipped while its row was out of view, which now shows). Whether one changed. */
    private fun sampleScroller(s: ScrollerState, moved: Boolean, nanos: Long): Boolean {
        val all = moved || s.stale
        s.stale = false
        val now = (nanos - origin) / 1e9
        var changed = false
        for (k in 0 until s.layers.size) {
            val l = s.layers[k]
            if (!all && !l.due && !(l.dashDeferred && shows(l))) continue
            if (evaluate(l, now) and EVAL_CHANGED != 0) changed = true
        }
        return changed
    }

    /** Each scroller where [source] has it ([scale]: device pixels a point in the last stream, whose translations
     * [source] gives), and the layers that follow it there, then the [unbound] layers. Whether one changed. */
    fun sampleScrolls(scale: Float, source: ScrollSource, nanos: Long = System.nanoTime()): Boolean {
        require(scale > 0f) { "scroll sample at scale $scale" }
        var changed = false
        for (k in 0 until scrollers.size()) {
            val s = scrollers.valueAt(k)
            for (axis in 0..1) {
                scrollAt.claim[axis] = 0f
                scrollAt.stream[axis] = s.stream[axis]
                scrollAt.painted[axis] = s.painted[axis]
                scrollAt.streamClaim[axis] = s.claim[axis]
                scrollAt.known[axis] = s.known[axis]
            }
            source.at(s.key, scrollAt)
            if (sample(s, scrollAt, scale, nanos)) changed = true
        }
        val now = (nanos - origin) / 1e9
        for (k in 0 until unbound.size) if (evaluate(unbound[k], now) and EVAL_CHANGED != 0) changed = true
        unbound.clear()
        return changed
    }

    /** A paint drew every group untranslated, each scroller's rows where [painted] says ([Native.painted]), and a
     * scroller whose rows it says nothing of where the reader has it, unless a track the paint carries says otherwise
     * ([state]). */
    fun repainted(painted: IntArray?) {
        paintedAt = painted
        movedAt = null
        movedStream = null
        movedScale = 0f
        drivenAt.clear()
        for (k in 0 until scrollers.size()) {
            val s = scrollers.valueAt(k)
            if (!painted(s)) for (axis in 0..1) { s.painted[axis] = s.stream[axis]; s.claim[axis] = 0f }
            s.stale = true
        }
    }

    /** Whether any layer still has a pending sample or live track. */
    fun playing() = layers.values.any { !it.settled }

    companion object {
        const val HEADER_WORDS = 17
        const val MODE_CLOCK = 0
        const val MODE_HELD = 1
        const val MODE_SCROLL = 2
        private const val DRIVEN_WORDS = 4
        private const val EVAL_LIVE = 1
        private const val EVAL_CHANGED = 2

        private fun progress(e: Easing?, input: Double, before: Boolean = false): Double {
            val x = input.coerceIn(0.0, 1.0)
            e ?: return x
            return when (e.kind) {
                1 -> bezier(e.p[0].toDouble(), e.p[1].toDouble(), e.p[2].toDouble(), e.p[3].toDouble(), x)
                2 -> steps(e.p[0].toInt(), e.p[1].toInt(), x, before)
                3 -> piecewise(e.p, x)
                else -> x
            }
        }

        private fun axis(c1: Double, c2: Double, t: Double): Double { val i = 1 - t; return 3 * i * i * t * c1 + 3 * i * t * t * c2 + t * t * t }
        private fun slope(c1: Double, c2: Double, t: Double): Double { val i = 1 - t; return 3 * i * i * c1 + 6 * i * t * (c2 - c1) + 3 * t * t * (1 - c2) }

        private fun bezier(x1: Double, y1: Double, x2: Double, y2: Double, x: Double): Double {
            if (x <= 0.0) return 0.0
            if (x >= 1.0) return 1.0
            var t = x
            var solved = false
            for (k in 0 until 8) {
                val err = axis(x1, x2, t) - x
                if (Math.abs(err) < 1e-7) { solved = true; break }
                val d = slope(x1, x2, t)
                if (Math.abs(d) < 1e-6) break
                t -= err / d
            }
            if (!solved) {
                var lo = 0.0; var hi = 1.0; t = x
                for (k in 0 until 64) {
                    if (hi - lo <= 1e-7) break
                    if (axis(x1, x2, t) < x) lo = t else hi = t
                    t = (lo + hi) * 0.5
                }
            }
            return axis(y1, y2, t)
        }

        /** Steps: position 0 jump-start, 1 jump-end, 2 jump-none, 3 jump-both. */
        private fun steps(count: Int, position: Int, x: Double, before: Boolean): Double {
            var current = Math.floor(x * count)
            if (position == 0 || position == 3) current += 1.0
            if (before && (x * count) % 1.0 == 0.0) current -= 1.0
            if (current < 0) current = 0.0
            val jumps = when (position) { 2 -> count - 1.0; 3 -> count + 1.0; else -> count.toDouble() }
            if (current > jumps) current = jumps
            return current / jumps
        }

        /** CSS linear(), matching motion/src/easing.rs, including Chrome's rule for duplicate first inputs. */
        internal fun piecewise(p: FloatArray, x: Double): Double {
            val n = p.size / 2
            if (n == 0) return x
            if (n == 1) return p[1].toDouble()
            for (k in n - 1 downTo 0) {
                if (x == p[2 * k].toDouble()) return p[2 * k + 1].toDouble()
            }
            var b = 1
            while (b < n - 1 && p[2 * b] <= x) b++
            val ai = p[2 * b - 2].toDouble()
            val ao = p[2 * b - 1].toDouble()
            val bi = p[2 * b].toDouble()
            val bo = p[2 * b + 1].toDouble()
            return if (bi == ai) bo else ao + (bo - ao) * (x - ai) / (bi - ai)
        }
    }
}
