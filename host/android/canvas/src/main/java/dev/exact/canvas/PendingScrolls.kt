package dev.exact.canvas

import android.graphics.RenderNode
import android.util.SparseArray

/**
 * The reader's moves that no publication includes yet, in ascending sequence order: a finger's (or a pan's) move of
 * one scroller, across and down, and a driver's scroll down of the feed. With exact2's feed and each scroller group's
 * translation as of the last publication taken, and the travel exact2 told of each scroller it states.
 *
 * exact2 takes a step's finger moves in order and then its driver scrolls summed, on the feed (`Owner.step`: the
 * `Native.scrolled` loop, then one `Native.scroll`, which clamps); a finger's move down of a scroller other than the
 * page makes that scroller the feed (`CanvasHost::scrolled`). Each move here carries the step [Owner] put it in, so a
 * prediction takes them as exact2 will: per step, the fingers' moves, then the drivers' sum on the feed those leave.
 * Every prediction of where a scroller is, its group's and its layers', reads these moves from here, each counted once.
 * Where the moves a publication took left a scroller is that publication's to say: its statement of each scroller the
 * reader is told of, and of the feed a driver moves ([driven]).
 *
 * Primitive parallel arrays keep the scroll path free of boxing.
 */
internal class PendingScrolls {
    fun interface BaseShift {
        fun shift(id: Int, dx: Float, dy: Float)
    }

    /** A scroller's travel, offset and claim displacement in points, as the last publication that stated it has them:
     * what a move of it is clamped to here, as exact2 clamps it. [across]: a statement told where it is across, which a
     * driver's ([driven]) does not; until one does, [x] and the travel across are unknown. */
    private class Range(
        var minX: Float, var maxX: Float, var minY: Float, var maxY: Float, var x: Float, var y: Float,
        var claimX: Float = 0f, var claimY: Float = 0f, var across: Boolean = true,
    )

    private var size = 0
    private var seqs = IntArray(8)
    /** The [Owner] step that takes each entry (ascending): a step's driver scrolls are one, clamped once. */
    private var steps = IntArray(8)
    /** A finger move's scroller and revision; unused for a driver's, whose scroller is the feed ([resolve]). */
    private var targets = IntArray(8)
    private var revs = IntArray(8)
    private var dxs = FloatArray(8)
    private var dys = FloatArray(8)
    /** Each entry's device pixels a point as the reader sent it, which exact2 divides its pixels by. */
    private var scales = FloatArray(8)
    private var drivers = BooleanArray(8)
    /** Each entry's scroller, as [resolve] last found it. */
    private var resolved = IntArray(8)
    private var resolvedDirty = false

    /** exact2's feed as of the last publication taken (0: none). */
    var feed = 0
        private set

    /** Non-zero group translations in device pixels as of the last publication taken, stored in a primitive
     * open-addressed map so zero-offset groups stay absent and updates allocate nothing. */
    private var baseKeys = IntArray(16)
    private var baseXs = FloatArray(16)
    private var baseYs = FloatArray(16)
    private var baseCount = 0
    private val ranges = SparseArray<Range>()

    /** [walk]'s answer: where the moves leave the scroller in points; the pixels they sent; and the scale all of them
     * were sent at, NaN if they were not all sent at one or a clamp took any. */
    private val walked = FloatArray(3)

    /** A finger's move of scroller [id] at revision [rev] by ([dx], [dy]) device pixels at [scale], the main thread's
     * [seq]th, in [Owner] step [step]. */
    fun finger(seq: Int, step: Int, id: Int, dx: Float, dy: Float, scale: Float, rev: Int = 0) =
        add(seq, step, id, dx, dy, scale, false, rev)

    /** A driver's scroll of the feed by [dy] device pixels at [scale], the main thread's [seq]th, in [Owner] step
     * [step]. */
    fun driver(seq: Int, step: Int, dy: Float, scale: Float) = add(seq, step, 0, 0f, dy, scale, true, 0)

    private fun add(seq: Int, step: Int, target: Int, dx: Float, dy: Float, scale: Float, driver: Boolean, rev: Int) {
        require(dx.isFinite() && dy.isFinite()) { "non-finite pending scroll ($dx, $dy)" }
        require(scale.isFinite() && scale > 0f) { "scroll $seq sent at scale $scale" }
        require(size == 0 || seqs[size - 1] < seq) { "scroll $seq sent after scroll ${seqs[size - 1]}" }
        require(size == 0 || steps[size - 1] <= step) { "scroll $seq in step $step, after step ${steps[size - 1]}" }
        // A window change ends a step ([Owner.window]): exact2 takes all of a step's scrolls at one scale.
        require(size == 0 || steps[size - 1] != step || scales[size - 1] == scale) {
            "scroll $seq at scale $scale in step $step, which took one at ${scales[size - 1]}"
        }
        if (size == seqs.size) {
            val next = size * 2
            seqs = seqs.copyOf(next)
            steps = steps.copyOf(next)
            targets = targets.copyOf(next)
            revs = revs.copyOf(next)
            dxs = dxs.copyOf(next)
            dys = dys.copyOf(next)
            scales = scales.copyOf(next)
            drivers = drivers.copyOf(next)
            resolved = resolved.copyOf(next)
        }
        seqs[size] = seq
        steps[size] = step
        targets[size] = target
        revs[size] = rev
        dxs[size] = dx
        dys[size] = dy
        scales[size] = scale
        drivers[size] = driver
        size++
        resolvedDirty = true
    }

    /** Whether entry [k] is a finger's move down of a scroller other than the page: it makes that scroller the feed. */
    private fun feeds(k: Int) = !drivers[k] && dys[k] != 0f && targets[k] != 0

    /** The entry after step [k]'s last. */
    private fun stepEnd(k: Int): Int {
        var end = k + 1
        while (end < size && steps[end] == steps[k]) end++
        return end
    }

    /** Each entry's scroller into [resolved]: a finger's its own, a driver's the feed as its step's finger moves leave
     * it. */
    private fun resolve() {
        if (!resolvedDirty) return
        resolvedDirty = false
        var cur = feed
        var k = 0
        while (k < size) {
            val end = stepEnd(k)
            for (j in k until end) if (feeds(j)) cur = targets[j]
            for (j in k until end) resolved[j] = if (drivers[j]) cur else targets[j]
            k = end
        }
    }

    /** The feed once exact2 takes every pending move. */
    fun current(): Int {
        for (k in size - 1 downTo 0) if (feeds(k)) return targets[k]
        return feed
    }

    /** Drop finger moves of scroller [id], which exact2 rejects: it moved the scroller on (a new revision), or no longer
     * tells the reader of it. */
    fun dropFingers(id: Int) {
        var out = 0
        for (k in 0 until size) {
            if (!drivers[k] && targets[k] == id) continue
            if (out != k) {
                seqs[out] = seqs[k]; steps[out] = steps[k]; targets[out] = targets[k]; revs[out] = revs[k]
                dxs[out] = dxs[k]; dys[out] = dys[k]; scales[out] = scales[k]; drivers[out] = drivers[k]
            }
            out++
        }
        size = out
        resolvedDirty = true
    }

    /** Scroller [id]'s group translation as of the last publication, across then down, into [out]. */
    fun base(id: Int, out: FloatArray) {
        val slot = findBase(id)
        if (slot < 0) {
            out[0] = 0f
            out[1] = 0f
        } else {
            out[0] = baseXs[slot]
            out[1] = baseYs[slot]
        }
    }

    fun setBase(id: Int, x: Float, y: Float) {
        if (id == 0) return
        if (x == 0f && y == 0f) {
            if (removeBase(id)) placed.add(id)
            return
        }
        putBase(id, x, y)
    }

    /** A publication without drawing took scroller [id]'s moves: its group is drawn ([dx], [dy]) px farther. */
    fun shiftBase(id: Int, dx: Float, dy: Float) {
        if (id == 0 || (dx == 0f && dy == 0f)) return
        val slot = findBase(id)
        if (slot < 0) {
            putBase(id, -dx, -dy)
            return
        }
        val nx = baseXs[slot] - dx
        val ny = baseYs[slot] - dy
        if (nx == 0f && ny == 0f) {
            removeBaseAt(slot)
            placed.add(id)
        } else {
            baseXs[slot] = nx
            baseYs[slot] = ny
        }
    }

    /** A paint drew every group untranslated. */
    fun clearBases() {
        if (baseCount == 0) return
        baseKeys.fill(0)
        baseCount = 0
    }

    /** [Scrolling] stopped placing scroller [id]: revisit it on the next [place] pass so its group returns to base. */
    fun reclaim(id: Int) {
        if (id != 0) placed.add(id)
    }

    private fun hash(id: Int, mask: Int) = (id * -1640531527) and mask

    private fun findBase(id: Int): Int {
        if (id == 0 || baseCount == 0) return -1
        val mask = baseKeys.size - 1
        var slot = hash(id, mask)
        for (probes in 0 until baseKeys.size) {
            val k = baseKeys[slot]
            if (k == 0) return -1
            if (k == id) return slot
            slot = (slot + 1) and mask
        }
        return -1
    }

    private fun putBase(id: Int, x: Float, y: Float) {
        val existing = findBase(id)
        if (existing >= 0) {
            baseXs[existing] = x
            baseYs[existing] = y
            return
        }
        if ((baseCount + 1) * 2 > baseKeys.size) growBases()
        val mask = baseKeys.size - 1
        var slot = hash(id, mask)
        for (probes in 0 until baseKeys.size) {
            if (baseKeys[slot] == 0) {
                baseKeys[slot] = id
                baseXs[slot] = x
                baseYs[slot] = y
                baseCount++
                return
            }
            slot = (slot + 1) and mask
        }
        throw IllegalStateException("base table full: $baseCount / ${baseKeys.size}")
    }

    private fun removeBase(id: Int): Boolean {
        val slot = findBase(id)
        if (slot < 0) return false
        removeBaseAt(slot)
        return true
    }

    private fun removeBaseAt(slot: Int) {
        baseCount--
        val mask = baseKeys.size - 1
        var hole = slot
        var cur = (hole + 1) and mask
        for (shift in 0 until baseKeys.size) {
            val next = baseKeys[cur]
            if (next == 0) break
            val ideal = hash(next, mask)
            if (((cur - ideal) and mask) >= ((cur - hole) and mask)) {
                baseKeys[hole] = next
                baseXs[hole] = baseXs[cur]
                baseYs[hole] = baseYs[cur]
                hole = cur
            }
            cur = (cur + 1) and mask
        }
        baseKeys[hole] = 0
    }

    private fun growBases() {
        val oldKeys = baseKeys
        val oldXs = baseXs
        val oldYs = baseYs
        val next = oldKeys.size * 2
        val newKeys = IntArray(next)
        val newXs = FloatArray(next)
        val newYs = FloatArray(next)
        val mask = next - 1
        for (i in oldKeys.indices) {
            val k = oldKeys[i]
            if (k == 0) continue
            var slot = hash(k, mask)
            var inserted = false
            for (probes in 0 until next) {
                if (newKeys[slot] == 0) {
                    newKeys[slot] = k
                    newXs[slot] = oldXs[i]
                    newYs[slot] = oldYs[i]
                    inserted = true
                    break
                }
                slot = (slot + 1) and mask
            }
            check(inserted) { "rehash base table full: $baseCount / $next" }
        }
        baseKeys = newKeys
        baseXs = newXs
        baseYs = newYs
    }

    /** A statement says scroller [id] is at ([x], [y]) points, scrolls from ([minX], [minY]) to ([maxX], [maxY]), and
     * is painted displaced by ([claimX], [claimY]) points. */
    fun stated(
        id: Int, x: Float, y: Float, minX: Float, maxX: Float, minY: Float, maxY: Float,
        claimX: Float = 0f, claimY: Float = 0f,
    ) {
        val loX = minOf(0f, minX); val hiX = maxOf(0f, maxX)
        val loY = minOf(0f, minY); val hiY = maxOf(0f, maxY)
        val r = ranges.get(id)
        if (r == null) {
            ranges.put(id, Range(loX, hiX, loY, hiY, x, y, claimX, claimY))
        } else {
            r.minX = loX; r.maxX = hiX; r.minY = loY; r.maxY = hiY
            r.x = x; r.y = y; r.claimX = claimX; r.claimY = claimY; r.across = true
        }
    }

    /** exact2 says the feed a driver moves, scroller [id], is [y] points down, scrolls down from [minY] to [maxY], and
     * is painted displaced by [claimY] points ([Native.driven]); a driver never moves it across. */
    fun driven(id: Int, y: Float, minY: Float, maxY: Float, claimY: Float = 0f) {
        require(y.isFinite() && claimY.isFinite() && minY <= maxY) {
            "scroller $id driven to $y (claim $claimY) within [$minY, $maxY]"
        }
        val r = ranges.get(id)
        if (r == null) {
            ranges.put(id, Range(Float.NEGATIVE_INFINITY, Float.POSITIVE_INFINITY, minY, maxY, 0f, y, 0f, claimY,
                across = false))
        } else {
            r.minY = minY; r.maxY = maxY; r.y = y; r.claimY = claimY
        }
    }

    /** A paint may have changed any scroller's travel: only the ranges of the scrollers [scrolling] is told of stay,
     * as their statement comes with the paint, and the feed a driver moves has its own again from [driven]. */
    fun repainted(scrolling: Scrolling) {
        for (k in ranges.size() - 1 downTo 0) if (!scrolling.tracks(ranges.keyAt(k))) ranges.removeAt(k)
    }

    /** Apply [deltaPx] device pixels sent at [sent] on [sideways] to scroller [id]'s range record, clamped to its
     * travel, into [applied]: the accepted delta in those pixels, and how far its rows are drawn for it in a stream at
     * [scale] (the painter's pixels, as the group's translation counts them; the delta at [scale] for a scroller no
     * statement told the offset of on that axis). */
    private fun applyDelta(id: Int, sideways: Boolean, deltaPx: Float, sent: Float, scale: Float) {
        applied[0] = deltaPx; applied[1] = deltaPx * (scale / sent)
        if (deltaPx == 0f) return
        val r = ranges.get(id) ?: return
        if (sideways && !r.across) return
        val cur = if (sideways) r.x else r.y
        val min = if (sideways) r.minX else r.minY
        val max = if (sideways) r.maxX else r.maxY
        val claim = if (sideways) r.claimX else r.claimY
        val raw = cur + deltaPx / sent
        val next = raw.coerceIn(min, max)
        if (sideways) r.x = next else r.y = next
        if (next != raw) applied[0] = (next - cur) * sent
        applied[1] = paintedPixel((next + claim) * scale) - paintedPixel((cur + claim) * scale)
    }
    private val applied = FloatArray(2)

    /** Scroller [id]'s pending moves on [sideways] from [from] points within [min] to [max], into [walked]: step by
     * step as `Owner.step` takes them, each finger's in order, then the drivers' summed, each clamped, and each in
     * points at the scale it was sent at, as exact2 divides it. */
    private fun walk(id: Int, sideways: Boolean, from: Float, min: Float, max: Float) {
        walked[0] = from; walked[1] = 0f; walked[2] = Float.NaN
        if (size == 0) return
        resolve()
        var at = from
        var travel = 0f
        var clamped = false
        // The scale every move was sent at, once one is; NaN once two differ.
        var sent = 0f
        var k = 0
        while (k < size) {
            val end = stepEnd(k)
            // Summed in the order the owner sums them ([mergedMoves] for finger runs, one sum for drivers), so the
            // float is the one exact2 scrolls by at the step's scale.
            var driven = 0f
            var drivenAt = 0f
            var j = k
            while (j < end) {
                if (drivers[j]) {
                    if (resolved[j] == id && !sideways) { driven += dys[j]; drivenAt = scales[j] }
                    j++
                    continue
                }
                val mid = targets[j]
                val mrev = revs[j]
                val mscale = scales[j]
                var rdx = dxs[j]
                var rdy = dys[j]
                j++
                while (j < end) {
                    if (drivers[j]) {
                        if (resolved[j] == id && !sideways) { driven += dys[j]; drivenAt = scales[j] }
                        j++
                        continue
                    }
                    if (targets[j] != mid || revs[j] != mrev || turns(rdx, dxs[j]) || turns(rdy, dys[j])) break
                    rdx += dxs[j]
                    rdy += dys[j]
                    j++
                }
                if (mid != id) continue
                val d = if (sideways) rdx else rdy
                if (d == 0f) continue
                travel += d
                val raw = at + d / mscale
                at = raw.coerceIn(min, max)
                if (at != raw) clamped = true
                sent = if (sent == 0f || sent == mscale) mscale else Float.NaN
            }
            if (driven != 0f) {
                travel += driven
                val raw = at + driven / drivenAt
                at = raw.coerceIn(min, max)
                if (at != raw) clamped = true
                sent = if (sent == 0f || sent == drivenAt) drivenAt else Float.NaN
            }
            k = end
        }
        walked[0] = at
        walked[1] = travel
        walked[2] = if (clamped || sent == 0f) Float.NaN else sent
    }

    /** Where scroller [id]'s pending moves take it from [from] points within [min] to [max] ([Scrolling]'s statement). */
    fun replay(id: Int, sideways: Boolean, from: Float, min: Float, max: Float): Float {
        walk(id, sideways, from, min, max)
        return walked[0]
    }

    /** Where scroller [id]'s pending moves leave it in points on [sideways], starting from [from] points, clamped to
     * the travel a statement told (unclamped when none). Keeps per-step IEEE-754 arithmetic for timeline sampling. */
    fun replay(id: Int, sideways: Boolean, from: Float): Float {
        if (size == 0) return from
        val r = ranges.get(id)
        val inf = Float.POSITIVE_INFINITY
        val min = if (r == null) -inf else if (sideways) r.minX else r.minY
        val max = if (r == null) inf else if (sideways) r.maxX else r.maxY
        walk(id, sideways, from, min, max)
        return walked[0]
    }

    /** How far scroller [id]'s pending moves take its rows in a stream at [scale], in device pixels `(dx, dy)`: within
     * its travel where a statement told it, as exact2 clamps them. */
    fun effective(id: Int, scale: Float, out: FloatArray) {
        require(scale > 0f) { "scroll at scale $scale" }
        val r = ranges.get(id)
        val inf = Float.POSITIVE_INFINITY
        val x = r?.x ?: 0f
        walk(id, true, x, r?.minX ?: -inf, r?.maxX ?: inf)
        out[0] = travelled(x, r != null && r.across, r?.claimX ?: 0f, scale)
        val y = r?.y ?: 0f
        walk(id, false, y, r?.minY ?: -inf, r?.maxY ?: inf)
        out[1] = travelled(y, r != null, r?.claimY ?: 0f, scale)
    }

    /** The last [walk]'s travel from [from] points in a stream at [scale]. From an offset a statement told ([known]),
     * displaced by [claim] points: the painter's pixel of where the moves leave the scroller less that of [from], where
     * exact2 will draw its rows. From an offset none told: the pixels as sent, when no clamp took any and all were sent
     * at [scale]; else its points'. */
    private fun travelled(from: Float, known: Boolean, claim: Float, scale: Float) = when {
        known -> paintedPixel((walked[0] + claim) * scale) - paintedPixel((from + claim) * scale)
        walked[2] == scale -> walked[1]
        else -> (walked[0] - from) * scale
    }

    /** Effective pending vertical pixel delta for scroller [id] at [scale]. */
    fun effectiveY(id: Int, scale: Float, scratch: FloatArray): Float {
        effective(id, scale, scratch)
        return scratch[1]
    }

    /** Place each group [scrolling] does not place where a publication translated it, less the pending moves that take
     * it on: each with such a translation or such a move, and each placed before, which goes back to where the last
     * publication has it once neither holds (a step's later finger move made another scroller the feed, or exact2
     * refused the moves). */
    fun place(
        scale: Float,
        scrolling: Scrolling,
        groups: HashMap<Int, RenderNode>,
        origins: PaintedOrigins,
        eff: FloatArray,
        at: FloatArray,
    ) {
        seen.clear()
        placing.clear()
        if (baseCount > 0) {
            for (k in baseKeys.indices) {
                val id = baseKeys[k]
                if (id != 0) place(id, scale, scrolling, groups, origins, eff, at)
            }
        }
        resolve()
        for (k in 0 until size) place(resolved[k], scale, scrolling, groups, origins, eff, at)
        for (k in 0 until placed.size) place(placed.at(k), scale, scrolling, groups, origins, eff, at)
        val last = placed
        placed = placing
        placing = last
        seenCount = seen.size
        placingCount = placed.size
        placedCount = placed.size
    }

    /** Open-addressed primitive int set with generation-stamped O(1) clear and compact O(size) iteration. */
    private class IntSet {
        private var keys = IntArray(16)
        private var stamps = IntArray(16)
        private var items = IntArray(8)
        private var stamp = 1
        var size = 0
            private set

        fun at(index: Int) = items[index]

        fun clear() {
            size = 0
            if (++stamp == 0) {
                stamps.fill(0)
                stamp = 1
            }
        }

        fun add(id: Int): Boolean {
            if ((size + 1) * 2 > keys.size) grow()
            val mask = keys.size - 1
            var slot = (id * -1640531527) and mask
            for (probes in 0 until keys.size) {
                if (stamps[slot] != stamp) {
                    keys[slot] = id
                    stamps[slot] = stamp
                    if (size == items.size) items = items.copyOf(size * 2)
                    items[size++] = id
                    return true
                }
                if (keys[slot] == id) return false
                slot = (slot + 1) and mask
            }
            throw IllegalStateException("int set full: $size / ${keys.size}")
        }

        private fun grow() {
            val next = keys.size * 2
            val newKeys = IntArray(next)
            val newStamps = IntArray(next)
            val mask = next - 1
            for (i in 0 until size) {
                val key = items[i]
                var slot = (key * -1640531527) and mask
                var inserted = false
                for (probes in 0 until next) {
                    if (newStamps[slot] != stamp) {
                        newKeys[slot] = key
                        newStamps[slot] = stamp
                        inserted = true
                        break
                    }
                    slot = (slot + 1) and mask
                }
                check(inserted) { "rehash int set full: $size / $next" }
            }
            keys = newKeys
            stamps = newStamps
        }
    }

    /** The groups [place] left displaced in its last pass, those it leaves displaced in this one, and those visited. */
    private var placed = IntSet()
    private var placing = IntSet()
    private val seen = IntSet()
    /** Observed counts from the last [place] pass (read by unit tests). */
    private var placedCount = 0
    private var placingCount = 0
    private var seenCount = 0

    private fun place(
        id: Int,
        scale: Float,
        scrolling: Scrolling,
        groups: HashMap<Int, RenderNode>,
        origins: PaintedOrigins,
        eff: FloatArray,
        at: FloatArray,
    ) {
        if (id == 0 || !seen.add(id)) return
        if (scrolling.places(id)) return
        val g = groups[id] ?: return
        if (translate(id, g, scale, origins, eff, at)) placing.add(id)
    }

    /** Group [id]'s node [g], made after the last [place] passed it by, for a scroller [Scrolling] does not place:
     * where that pass would have put it, and visited by the next as one it left displaced. */
    fun made(id: Int, scale: Float, g: RenderNode, origins: PaintedOrigins, eff: FloatArray, at: FloatArray) {
        if (id != 0 && translate(id, g, scale, origins, eff, at)) placed.add(id)
    }

    /** [g] where the last publication translated group [id], less its pending moves: whether that is displaced. */
    private fun translate(
        id: Int, g: RenderNode, scale: Float, origins: PaintedOrigins, eff: FloatArray, at: FloatArray,
    ): Boolean {
        base(id, at)
        effective(id, scale, eff)
        val tx = at[0] - eff[0]
        val ty = at[1] - eff[1]
        origins.translate(g, tx, ty)
        return tx != 0f || ty != 0f
    }

    /** A publication that names [pubFeed] as exact2's feed took every entry with `seq <= pubSeq`, in a stream at
     * [scale]: each finger's move, credited in order, at the scale it was sent at, to [layers] and the ranges, and,
     * without drawing ([baseShift]), to the groups' translations. Its driver scrolls are credited nowhere: where they
     * left the feed is the publication's to say ([driven]), and one that moved nothing drew nothing. */
    fun ack(pubSeq: Int, pubFeed: Int, scale: Float, layers: Layers, baseShift: BaseShift?) {
        require(scale > 0f) { "scroll at scale $scale" }
        var n = 0
        while (n < size && seqs[n] <= pubSeq) n++
        var k = 0
        while (k < n) {
            val end = minOf(stepEnd(k), n)
            var j = k
            while (j < end) {
                if (drivers[j]) { j++; continue }
                val to = targets[j]
                val rev = revs[j]
                val sent = scales[j]
                var rdx = dxs[j]
                var rdy = dys[j]
                j++
                while (j < end) {
                    if (drivers[j]) { j++; continue }
                    if (targets[j] != to || revs[j] != rev || turns(rdx, dxs[j]) || turns(rdy, dys[j])) break
                    rdx += dxs[j]
                    rdy += dys[j]
                    j++
                }
                if (to == 0) continue
                applyDelta(to, true, rdx, sent, scale)
                val accX = applied[0]; val drawnX = applied[1]
                applyDelta(to, false, rdy, sent, scale)
                layers.scrolled(to, accX, applied[0], sent)
                baseShift?.shift(to, drawnX, applied[1])
            }
            k = end
        }
        val left = size - n
        if (left > 0 && n > 0) {
            System.arraycopy(seqs, n, seqs, 0, left)
            System.arraycopy(steps, n, steps, 0, left)
            System.arraycopy(targets, n, targets, 0, left)
            System.arraycopy(revs, n, revs, 0, left)
            System.arraycopy(dxs, n, dxs, 0, left)
            System.arraycopy(dys, n, dys, 0, left)
            System.arraycopy(scales, n, scales, 0, left)
            System.arraycopy(drivers, n, drivers, 0, left)
        }
        size = left
        feed = pubFeed
        resolvedDirty = true
    }
}
