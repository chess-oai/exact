package dev.exact.canvas

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.HardwareRenderer
import android.graphics.RectF
import android.graphics.RenderNode
import java.nio.IntBuffer
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PlayerTest {
    private fun f(value: Int) = value.toFloat().toRawBits()
    private fun f(value: Float) = value.toRawBits()
    private val identity = intArrayOf(1, f(1), 0, 0, f(1), 0, 0)
    private fun rect(y: Int) = intArrayOf(0, f(y), f(200), f(40)) + IntArray(8)
    private fun blur(y: Int) = intArrayOf(42, 1, 0, f(8)) + rect(y)

    @Test fun pixelatedAnimationsRemainLiveHardwareDraws() {
        val recorded = ArrayList<Pair<Boolean, Int>>()
        val drawable = object : android.graphics.drawable.Drawable() {
            override fun getIntrinsicWidth() = 2
            override fun getIntrinsicHeight() = 1
            override fun draw(canvas: Canvas) { recorded.add(canvas.isHardwareAccelerated to bounds.width()) }
            override fun setAlpha(alpha: Int) {}
            override fun setColorFilter(filter: android.graphics.ColorFilter?) {}
            @Deprecated("Drawable requires it")
            override fun getOpacity() = android.graphics.PixelFormat.TRANSLUCENT
        }
        val player = Player(emptyMap()).apply {
            width = 8; height = 4
            animated = { drawable }
        }
        val page = RenderNode("page").apply { setPosition(0, 0, 8, 4) }
        for (width in listOf(4, 5)) {
            recorded.clear()
            val ops = identity + intArrayOf(49, 2, 8, 1, 0, 0, f(width), f(2))
            player.replay(page.beginRecording(), IntBuffer.wrap(ops), 0, ops.size)
            page.endRecording()
            assertEquals(listOf(true to if (width == 4) 4 else 6), recorded)
            assertTrue(page.hasDisplayList())
        }
    }

    private fun stream(backdrops: List<IntArray>): IntBuffer {
        val words = ArrayList<Int>()
        words.addAll(identity.toList())
        words.addAll((intArrayOf(4, 0, 0, f(200), f(200)) + IntArray(8)).toList())
        words.addAll(listOf(20, 7))
        for (row in 0..2) {
            // A definition and a row id both contain 21, the GROUP_END opcode.
            val body = intArrayOf(2, 21, 0, 0, f(200), f(80)) + IntArray(8) + intArrayOf(16)
            words.addAll((intArrayOf(15, 21 + row, 0, 200, 80, body.size) + body).toList())
            words.addAll(listOf(17, 21 + row, 0, f(row * 80)))
        }
        words.addAll(listOf(21, 6))
        for (backdrop in backdrops) words.addAll((identity + backdrop).toList())
        return IntBuffer.wrap(words.toIntArray())
    }

    @Test fun backdropsReuseScrollerRowsOnEveryRecording() {
        val cases = listOf(
            listOf(blur(160)),
            listOf(intArrayOf(27, f(8)) + rect(160)),
            listOf(intArrayOf(42, 1, 1, 0) + rect(0)),
            listOf(blur(160), blur(40)),
        )
        for ((case, backdrops) in cases.withIndex()) for (withHolder in listOf(false, true)) {
            val scroller = RenderNode("scroller").apply { setClipToBounds(false) }
            val stretch = RenderNode("stretch").apply {
                setPosition(0, 0, 200, 200)
                beginRecording().drawRenderNode(scroller)
                endRecording()
            }
            val rows = listOf(Color.RED, Color.GREEN, Color.BLUE).map { color ->
                RenderNode("row").apply {
                    setPosition(0, 0, 200, 80)
                    beginRecording().drawColor(color)
                    endRecording()
                }
            }
            val reads = ArrayList<Int>()
            val holders = ArrayList<Int>()
            val player = Player(emptyMap()).apply {
                width = 200; height = 200
                group = { id -> assertEquals(7, id); scroller }
                row = { id -> reads.add(id); rows[id - 21] }
                holder = { id -> holders.add(id); if (withHolder) stretch else null }
            }
            val ops = stream(backdrops)
            val page = RenderNode("page").apply { setPosition(0, 0, 200, 200) }
            repeat(2) { frame ->
                reads.clear(); holders.clear()
                player.replay(page.beginRecording(), ops, 0, ops.limit())
                page.endRecording()
                val label = "case $case, holder $withHolder, frame $frame"
                assertEquals("$label: only the page records rows", listOf(21, 22, 23), reads)
                // The second of two filters draws the first's node again rather than replaying the group under it.
                val draws = if (backdrops.size == 2) 3 else 2
                assertEquals("$label: each replay draws the group or its holder", List(draws) { 7 }, holders)
                assertTrue("$label: the scroller remains recorded", scroller.hasDisplayList())
            }
        }
    }

    /** Stripes, then [n] overlapping materials, each a blur and a translucent tint: a map's floating controls. */
    private fun stackedMaterials(n: Int): IntArray {
        var ops = identity
        for ((k, color) in listOf(Color.RED, Color.BLUE, Color.GREEN, Color.BLACK, Color.YELLOW).withIndex())
            ops += intArrayOf(2, color) + rect(k * 40)
        for (k in 0 until n) ops += blur(10 + k * 30) + intArrayOf(2, 0x40FFFFFF) + rect(10 + k * 30)
        return ops
    }

    @Test fun stackedBackdropsAreEachBuiltOnceAFrame() {
        for (n in 1..5) {
            val ops = stackedMaterials(n)
            for (reuse in listOf(true, false)) {
                val player = Player(emptyMap()).apply { width = 200; height = 200; reuseBuiltBackdrops = reuse }
                val page = RenderNode("page").apply { setPosition(0, 0, 200, 200) }
                repeat(2) {
                    val before = player.backdropBuildsForTest
                    player.replay(page.beginRecording(), IntBuffer.wrap(ops), 0, ops.size)
                    page.endRecording()
                    // Rebuilding each earlier material inside each later one's replay doubled the blurs per material.
                    val expected = if (reuse) n else (1 shl n) - 1
                    assertEquals("$n materials, reuse $reuse", expected, player.backdropBuildsForTest - before)
                }
            }
        }
    }

    /** Four materials, the last three under a rotation, a scale and a fractional translation, the third also inside
     * a CSS `filter` (op 53), so a reused node is drawn under a shift other than the one it was built under. */
    private fun transformedMaterials(resetAfterFilter: Boolean = false): IntArray {
        val material = { y: Int -> blur(y) + intArrayOf(2, 0x40FFFFFF) + rect(y) }
        val (cos, sin) = Math.cos(Math.toRadians(10.0)).toFloat() * 1.2f to Math.sin(Math.toRadians(10.0)).toFloat() * 1.2f
        return stackedMaterials(0) + material(10) +
            intArrayOf(1, f(cos), f(sin), f(-sin), f(cos), f(3.5f), f(2.25f)) + material(40) +
            intArrayOf(53, 9, f(0), f(60), f(200), f(140), 0, 1, 0, f(2), f(2)) + material(70) + intArrayOf(54) +
            (if (resetAfterFilter) identity else intArrayOf()) +
            material(100)
    }

    @Test fun reusedBackdropsDrawTheSamePixels() {
        fun draw(ops: IntArray, reuse: Boolean): IntArray {
            val player = Player(emptyMap()).apply { width = 200; height = 200; reuseBuiltBackdrops = reuse }
            val page = RenderNode("page").apply { setPosition(0, 0, 200, 200) }
            player.replay(page.beginRecording(), IntBuffer.wrap(ops), 0, ops.size)
            page.endRecording()
            assertEquals("builds, reuse $reuse", if (reuse) 4 else 15, player.backdropBuildsForTest)
            val out = IntArray(200 * 200)
            pixels(page) { it.getPixels(out, 0, 200, 0, 0, 200, 200) }
            return out
        }
        for ((name, ops) in listOf(
            "stacked" to stackedMaterials(4),
            "transformed" to transformedMaterials(),
            "transformed-reset" to transformedMaterials(resetAfterFilter = true),
        )) {
            val reused = draw(ops, true); val rebuilt = draw(ops, false)
            assertTrue("$name: the materials blurred nothing", reused.toSet().size > 8)
            var worst = 0
            for (k in reused.indices) for (shift in intArrayOf(0, 8, 16, 24))
                worst = maxOf(worst, Math.abs(((reused[k] ushr shift) and 0xff) - ((rebuilt[k] ushr shift) and 0xff)))
            assertEquals("$name: reused and rebuilt backdrops differ by up to $worst a channel", 0, worst)
        }
    }

    @Test fun aStationaryClipContainsTheMovingGroupAndItsRetainedRows() {
        val group = RenderNode("rows").apply { setClipToBounds(false) }
        val row = RenderNode("row").apply { setPosition(0, 0, 30, 10) }
        fun record(color: Int) {
            row.beginRecording().drawColor(color)
            row.endRecording()
        }
        record(Color.BLUE)
        val player = Player(emptyMap()).also {
            it.width = 80; it.height = 80
            it.group = { group }; it.row = { row }
        }
        val page = RenderNode("page").apply { setPosition(0, 0, 80, 160) }
        val drawn = ArrayList<RenderNode>()
        val outer = object : Canvas(Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888)) {
            override fun drawRenderNode(node: RenderNode) { drawn.add(node) }
        }
        fun clip(x: Int, y: Int, w: Int, h: Int) = intArrayOf(4, f(x), f(y), f(w), f(h)) + IntArray(8)
        val rows = intArrayOf(20, 7, 17, 1, f(10), f(100), 21)
        fun draw(clips: List<IntArray>, expected: List<Int>, transform: IntArray = identity) {
            val ops = transform + clips.fold(intArrayOf()) { a, b -> a + b } + rows + IntArray(clips.size) { 6 }
            player.replay(outer, IntBuffer.wrap(ops), 0, ops.size)
            val port = drawn.removeAt(0)
            assertNotSame(group, port)
            assertTrue(port.clipToBounds)
            assertEquals(expected, listOf(port.left, port.top, port.right, port.bottom))
            page.beginRecording().drawRenderNode(port)
            page.endRecording()
        }
        draw(listOf(clip(0, 0, 80, 80)), listOf(0, 0, 80, 80))
        // An unclipped ancestor may paint beyond the nominal 80-pixel recording.
        draw(listOf(clip(0, 40, 65, 80)), listOf(0, 40, 65, 120))
        group.translationY = -10f
        pixels(page) { assertEquals(Color.BLUE, it.getPixel(18, 92)) }
        draw(listOf(clip(10, 10, 50, 40), clip(5, 20, 35, 45)), listOf(10, 20, 40, 50))
        // Bring an already recorded row through the lower edge without replaying the page.
        group.translationY = -55f
        pixels(page) {
            assertEquals(Color.BLUE, it.getPixel(18, 46))
            assertEquals(Color.TRANSPARENT, it.getPixel(18, 50))
        }
        record(Color.RED)
        pixels(page) { assertEquals(Color.RED, it.getPixel(18, 46)) }
        val project = intArrayOf(48, f(1), 0, 0, 0, f(1), 0, 0, 0.001f.toBits(), f(1))
        draw(listOf(clip(20, 40, 80, 80)), listOf(17, 38, 97, 108), project)
    }

    @Test fun aOnePixelPortKeepsItsColumnInAShiftedRecording() {
        val shift = 1 shl 24
        val group = RenderNode("group").apply { setClipToBounds(false); setPosition(0, 0, 8, 8); translationX = shift.toFloat() }
        val player = Player(emptyMap()).also { it.width = 8; it.height = 8; it.group = { group } }
        val page = RenderNode("page").apply { setPosition(0, 0, 8, 8) }
        val moved = intArrayOf(1, f(1), 0, 0, f(1), f(shift), 0)
        fun stripe(x: Int, color: Int) = intArrayOf(2, color, f(x), 0, f(1), f(8)) + IntArray(8)
        val body = identity + stripe(0, Color.RED) + stripe(1, Color.BLUE)
        player.replay(group.beginRecording(), IntBuffer.wrap(body), 0, body.size)
        group.endRecording()
        for (x in 0..1) {
            val clip = intArrayOf(4, f(x), 0, f(1), f(8)) + IntArray(8)
            val ops = moved + clip + intArrayOf(20, 7) + body + intArrayOf(21, 6)
            player.replayAt(page.beginRecording(), IntBuffer.wrap(ops), 0, ops.size, shift.toFloat(), 0f, reuseGroups = true)
            page.endRecording()
            pixels(page) {
                assertEquals(if (x == 0) Color.RED else Color.BLUE, it.getPixel(x, 3))
                assertEquals(Color.TRANSPARENT, it.getPixel(1 - x, 3))
            }
        }
    }

    @Test fun aGroupInsideAFilterDrawsAtItsPagePosition() {
        val graph = PaintedOrigins().apply { tracksFrames = true }
        val group = RenderNode("group").apply { setClipToBounds(false) }
        val row = RenderNode("row").apply { setPosition(0, 0, 40, 20) }
        row.beginRecording().drawColor(Color.RED)
        row.endRecording()
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            origins = graph
            this.group = { group }
            this.row = { row }
        }
        // Identity color matrix filter at y=40..100 (shifts filter recording origin by y=40).
        val idMatrix = FloatArray(20).apply { this[0] = 1f; this[6] = 1f; this[12] = 1f; this[18] = 1f }
        val filter = intArrayOf(53, 27, f(0), f(40), f(100), f(60), 0, 1, 1) + idMatrix.map { it.toRawBits() }.toIntArray()
        val clip = intArrayOf(4, f(0), f(40), f(100), f(60)) + IntArray(8)
        val ops = identity + filter + clip + intArrayOf(20, 1, 17, 9, f(10), f(70), 21, 6, 54)
        val page = RenderNode("page").apply { setPosition(0, 0, 100, 100) }
        player.replay(page.beginRecording(), IntBuffer.wrap(ops), 0, ops.size)
        page.endRecording()
        pixels(page) {
            assertEquals(Color.RED, it.getPixel(20, 80))
            assertEquals(Color.TRANSPARENT, it.getPixel(20, 45))
        }
        val m = android.graphics.Matrix()
        val pt = floatArrayOf(0f, 0f)
        assertTrue(graph.transform(row, m))
        m.mapPoints(pt)
        assertEquals(10f, pt[0], 0.5f)
        assertEquals(70f, pt[1], 0.5f)
    }

    private fun bitmap(page: RenderNode): Bitmap =
        HardwareRenderer::class.java.getDeclaredMethod("createHardwareBitmap", RenderNode::class.java,
            Int::class.javaPrimitiveType, Int::class.javaPrimitiveType).invoke(null, page, page.width, page.height) as Bitmap

    private fun pixels(page: RenderNode, check: (Bitmap) -> Unit) {
        val hardware = bitmap(page)
        val copy = hardware.copy(Bitmap.Config.ARGB_8888, false)
        try { check(copy) } finally { copy.recycle(); hardware.recycle() }
    }

    /** A shader and the shape it paints (op 43 before op 2) are one draw: a played gradient, a press's ripple, is
     * scaled as it is drawn, with no offscreen layer. */
    @Test fun aShadedShapeIsOneShape() {
        val shaded = identity + intArrayOf(43, 0, 2, Color.BLUE) + rect(0)
        val two = shaded + intArrayOf(2, Color.BLUE) + rect(40)
        val player = Player(emptyMap())
        assertTrue(player.singleShape(IntBuffer.wrap(shaded), 0, shaded.size))
        assertFalse(player.singleShape(IntBuffer.wrap(two), 0, two.size))
    }

    /** A layer whose drawing the reader cannot bound (a picture's slot, a scroller's rows) is the window's size, not
     * the view's clip: an edge box's background in it reaches past the view into the bars' bands. */
    @Test fun anUnboundedLayerReachesTheWindow() {
        val fill = intArrayOf(2, Color.BLUE, 0, f(-20), f(80), f(40)) + IntArray(8)
        val ops = identity + intArrayOf(7, 0.5f.toRawBits(), 23, 1) + fill + fill + intArrayOf(6)
        var bounds: RectF? = null
        val canvas = object : Canvas(Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888)) {
            override fun saveLayerAlpha(rect: RectF?, alpha: Int): Int {
                bounds = rect?.let(::RectF)
                return super.saveLayerAlpha(rect, alpha)
            }
        }
        Player(emptyMap()).apply { width = 80; height = 80; window.set(0f, -20f, 80f, 100f) }
            .replay(canvas, IntBuffer.wrap(ops), 0, ops.size)
        assertEquals(RectF(-1f, -21f, 81f, 101f), bounds)
    }

    /** SVG's `stroke-miterlimit`, op 13's word after the join: a 28° corner, whose miter is 4.1 widths long, is
     * bevelled at the initial limit of 4 and mitered at 10, as the other painters draw it. */
    @Test fun aStrokeTakesItsMiterLimit() {
        fun tip(limit: Float): Int {
            val corner = intArrayOf(3, 0, f(10), f(50), 1, f(50), f(40), 1, f(10), f(30))
            val ops = identity + intArrayOf(13, Color.BLUE, f(8), 0, 0, limit.toRawBits()) + corner
            val bitmap = Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888)
            Player(emptyMap()).apply { width = 80; height = 80 }
                .replay(Canvas(bitmap), IntBuffer.wrap(ops), 0, ops.size)
            return bitmap.getPixel(60, 40)
        }
        assertEquals(0, tip(4f))
        assertEquals(Color.BLUE, tip(10f))
    }

    @Test fun collectingAHostedViewsClipPreservesThePaint() {
        val node = RenderNode("module").apply { setPosition(0, 0, 60, 60) }
        val clip = intArrayOf(4, f(10), f(20), f(40), f(30)) + IntArray(8)
        val draw = intArrayOf(28, 1, 2, 0, 0, f(60), f(60)) + IntArray(9)
        val stream = identity + clip + draw + intArrayOf(6)
        fun paint(collect: Boolean): Bitmap {
            val graph = PaintedOrigins().apply { hasHostedViews = collect }
            val bitmap = Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888)
            val canvas = object : Canvas(bitmap) {
                override fun drawRenderNode(node: RenderNode) { drawColor(Color.BLUE) }
            }
            Player(emptyMap()).apply { origins = graph; native = { node } }
                .replay(canvas, IntBuffer.wrap(stream), 0, stream.size)
            if (collect) {
                val visible = RectF(0f, 0f, 60f, 60f)
                assertTrue(graph.transform(node, android.graphics.Matrix(), visible))
                assertEquals(RectF(10f, 20f, 50f, 50f), visible)
            }
            return bitmap
        }
        val without = paint(false)
        assertEquals(Color.BLUE, without.getPixel(10, 20))
        assertEquals(Color.TRANSPARENT, without.getPixel(9, 20))
        assertTrue(without.sameAs(paint(true)))
    }

    @Test fun anIframeKeepsItsFilterOriginAndItsOwnPaintClip() {
        val graph = PaintedOrigins().apply { tracksFrames = true }
        val frame = RenderNode("frame").apply { setPosition(0, 0, 200, 100) }
        val root = RenderNode("root")
        val player = Player(emptyMap()).apply { origins = graph; native = { frame } }
        val blur = intArrayOf(53, 9, 0, f(200), f(300), f(180), 0, 1, 0, f(4), f(4))
        val half = 0.5f.toRawBits()
        val transform = intArrayOf(1, half, 0, 0, half, 0, f(225))
        val draw = intArrayOf(28, 1, 1, 0, 0, f(200), f(100)) + IntArray(9)
        val ops = identity + blur + transform + draw + intArrayOf(54)
        player.replay(root.beginRecording(400, 600), IntBuffer.wrap(ops), 0, ops.size)
        root.endRecording()
        val matrix = android.graphics.Matrix()
        val clip = RectF(0f, 0f, 200f, 100f)
        assertTrue(graph.transform(frame, matrix, clip))
        assertEquals(RectF(0f, 225f, 100f, 275f), clip)
        val slots = Slots(player) { true }
        slots.node(9)
        slots.set(9, IntBuffer.wrap(identity), 0, identity.size, player)
        assertTrue("an image arriving keeps the iframe in the page", graph.transform(frame, matrix))
    }

    /** A box's CSS filter (ops 53 and 54): its drawing goes into a node at the region's device bounds, which carries
     * the chain as a RenderEffect, and the walkers step over both ops. */
    @Test fun aFilterDrawsItsBoxIntoAnEffectNode() {
        val unchanged = IntArray(20).also { for (k in 0 until 4) it[k * 6] = f(1) }
        val ops = identity + intArrayOf(53, 27, f(10), f(10), f(40), f(30), 0, 1, 1) + unchanged +
            intArrayOf(2, Color.BLUE, f(20), f(20), f(10), f(10)) + IntArray(8) + intArrayOf(54)
        val buffer = IntBuffer.wrap(ops)
        var i = 0
        val walker = Structure()
        while (i < ops.size) i = walker.end(buffer, i)
        assertEquals(ops.size, i)
        val drawn = ArrayList<RenderNode>()
        val canvas = object : Canvas(Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888)) {
            override fun drawRenderNode(node: RenderNode) { drawn.add(node) }
        }
        Player(emptyMap()).apply { width = 80; height = 80 }.replay(canvas, buffer, 0, ops.size)
        val node = drawn.single()
        assertEquals(listOf(10, 10, 50, 40), listOf(node.left, node.top, node.right, node.bottom))
        assertTrue(node.hasDisplayList())
    }

    /** A chain in the box's space (op 53's k): the box's drawing goes into a node at its device bounds, which a second
     * node over the region at k pixels a unit draws and carries the chain in; only that second node is drawn here,
     * under the box's matrix. */
    @Test fun aFilterInTheBoxsSpaceDrawsItsBoxIntoANodeInThatSpace() {
        val sheared = intArrayOf(1, f(1), 0, f(0.5f), f(1), 0, 0)
        val ops = sheared + intArrayOf(53, 9, f(10), f(10), f(40), f(30), f(2), 1, 0, f(2), f(2)) +
            intArrayOf(2, Color.BLUE, f(20), f(20), f(10), f(10)) + IntArray(8) + intArrayOf(54)
        val drawn = ArrayList<RenderNode>()
        val canvas = object : Canvas(Bitmap.createBitmap(120, 120, Bitmap.Config.ARGB_8888)) {
            override fun drawRenderNode(node: RenderNode) { drawn.add(node) }
        }
        Player(emptyMap()).apply { width = 120; height = 120 }.replay(canvas, IntBuffer.wrap(ops), 0, ops.size)
        val node = drawn.single()
        assertEquals(listOf(20, 20, 100, 80), listOf(node.left, node.top, node.right, node.bottom))
        assertTrue(node.hasDisplayList())
    }

    /** A blue 20 × 20 square at (30, 30) on white, through [count] functions [fn] over the region (10, 10, 60, 60). */
    private fun filtered(count: Int, fn: IntArray): Bitmap {
        val ops = identity + intArrayOf(53, 6 + fn.size, f(10), f(10), f(60), f(60), 0, count) + fn +
            intArrayOf(2, Color.BLUE, f(30), f(30), f(20), f(20)) + IntArray(8) + intArrayOf(54)
        val page = RenderNode("page").apply { setPosition(0, 0, 80, 80) }
        val canvas = page.beginRecording()
        canvas.drawColor(Color.WHITE)
        Player(emptyMap()).apply { width = 80; height = 80 }.replay(canvas, IntBuffer.wrap(ops), 0, ops.size)
        page.endRecording()
        return bitmap(page)
    }

    /** The chain draws as the painter's: a blur spreads the box past its edge, a colour matrix scales its channels,
     * and a drop shadow goes under it, moved. */
    @Test fun aFilterDrawsItsChain() {
        val blurred = filtered(1, intArrayOf(0, f(4), f(4)))
        assertTrue("blurred past the edge", Color.red(blurred.getPixel(27, 40)) in 1..254)
        assertTrue("blue within", Color.red(blurred.getPixel(40, 40)) < 64)
        val half = IntArray(20).also { for (k in 0 until 3) it[k * 6] = 0.5f.toRawBits(); it[18] = f(1) }
        val dim = filtered(1, intArrayOf(1) + half)
        assertEquals("brightness(0.5)", 128f, Color.blue(dim.getPixel(40, 40)).toFloat(), 2f)
        assertEquals("white outside the box", Color.WHITE, dim.getPixel(20, 40))
        val shadow = filtered(1, intArrayOf(2, f(1), f(10), 0, Color.BLACK))
        assertTrue("the box above its shadow", Color.blue(shadow.getPixel(45, 40)) > 200)
        assertTrue("the shadow beside it", Color.blue(shadow.getPixel(55, 40)) < 80)
    }

    /** Op 55, a kept row through a matrix: the reader draws the row's node, and the node's box through the matrix is
     * what the op covers. */
    @Test fun aKeptRowIsDrawnThroughItsMatrix() {
        val node = RenderNode("row").apply {
            setPosition(0, 0, 100, 50)
            beginRecording().drawColor(Color.RED)
            endRecording()
        }
        val through = floatArrayOf(0.5f, 0f, 0f, 0.5f, 10f, 20f).map { it.toRawBits() }
        val ops = identity + intArrayOf(55, 9) + through
        val buffer = IntBuffer.wrap(ops)
        assertEquals(ops.size, Structure().end(buffer, identity.size))
        val reads = ArrayList<Int>()
        val player = Player(emptyMap()).apply {
            width = 200; height = 200
            row = { id -> reads.add(id); node }
        }
        val page = RenderNode("page").apply { setPosition(0, 0, 200, 200) }
        player.replay(page.beginRecording(), buffer, 0, ops.size)
        page.endRecording()
        assertEquals(listOf(9), reads)
        val bounds = RectF()
        assertTrue(Bounds().apply { row = { node } }.measure(buffer, 0, ops.size, bounds))
        // The node's 100×50 at half size from (10, 20), not its unscaled box.
        assertTrue("$bounds", bounds.contains(RectF(10f, 20f, 60f, 45f)) && bounds.right < 70f && bounds.bottom < 50f)
    }

    /** A paragraph's lines in one style are one text blob; a run in another colour is its own. */
    @Test fun runsInOneStyleAreDrawnTogether() {
        val font = android.graphics.fonts.Font.Builder(java.io.File("../../../apps/canvas-gallery/assets/ExposureSansOriginal03-Regular.ttf")).build()
        val calls = ArrayList<Int>()
        val canvas = object : Canvas(Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888)) {
            override fun drawGlyphs(ids: IntArray, idOffset: Int, positions: FloatArray, posOffset: Int, count: Int,
                font: android.graphics.fonts.Font, paint: android.graphics.Paint) { calls.add(count) }
        }
        fun run(color: Int, y: Int) = intArrayOf(9, 1, f(12), color, 0, 2, 36, f(0), f(y), 37, f(8), f(y))
        val ops = identity + run(Color.BLACK, 12) + run(Color.BLACK, 28) + run(Color.BLUE, 44)
        Player(mapOf(1 to font)).apply { width = 80; height = 80 }.replay(canvas, IntBuffer.wrap(ops), 0, ops.size)
        assertEquals(listOf(4, 2), calls)
    }

    @Implements(LegacyGlyphs::class, isInAndroidSdk = false)
    class GlyphOutlines {
        companion object {
            @JvmStatic @Implementation fun glyph(font: java.nio.ByteBuffer, index: Int, axes: IntArray, id: Int) =
                if (id == 99) intArrayOf(2, 1f.toBits(), 0, 0, 1, 1, Color.GREEN)
                else intArrayOf(1, 4, 0, 0, 0, 1, 1f.toBits(), 0, 1, 0, 1f.toBits(), 4)
        }
    }

    @Test fun concurrentShaderReadsKeepTheirOwnLocalMatrices() {
        fun linearShader(a: Float, d: Float, e: Float, fVal: Float): IntBuffer {
            val words = intArrayOf(
                43, 19, 0, 0,
                0, 0, f(100), 0, 0, 0,
                a.toRawBits(), 0, 0, d.toRawBits(), e.toRawBits(), fVal.toRawBits(),
                2, 0f.toRawBits(), Color.RED, 1f.toRawBits(), Color.BLUE,
            )
            return IntBuffer.wrap(words)
        }
        val firstOp = linearShader(2f, 3f, 10f, 20f)
        val secondOp = linearShader(4f, 5f, 30f, 40f)
        val firstExpected = floatArrayOf(2f, 0f, 10f, 0f, 3f, 20f, 0f, 0f, 1f)
        val secondExpected = floatArrayOf(4f, 0f, 30f, 0f, 5f, 40f, 0f, 0f, 1f)
        val barrier = java.util.concurrent.CyclicBarrier(2)
        val failure = java.util.concurrent.atomic.AtomicReference<Throwable>()

        fun worker(op: IntBuffer, expected: FloatArray): Thread = Thread {
            try {
                val scratchMatrix = android.graphics.Matrix()
                val scratchValues = FloatArray(9)
                val outMatrix = android.graphics.Matrix()
                val outValues = FloatArray(9)
                barrier.await(5, java.util.concurrent.TimeUnit.SECONDS)
                repeat(1000) { iter ->
                    val shader = if (iter % 2 == 0) Shaders.read(op, 0, scratchMatrix, scratchValues) else Shaders.read(op, 0)
                    assertNotNull(shader)
                    assertTrue(shader!!.getLocalMatrix(outMatrix))
                    outMatrix.getValues(outValues)
                    assertArrayEquals("iteration $iter", expected, outValues, 0f)
                }
            } catch (t: Throwable) {
                failure.compareAndSet(null, t)
            }
        }

        val t1 = worker(firstOp, firstExpected)
        val t2 = worker(secondOp, secondExpected)
        t1.start(); t2.start()
        t1.join(10_000); t2.join(10_000)
        assertFalse(t1.isAlive)
        assertFalse(t2.isAlive)
        failure.get()?.let { throw it }
    }

    @Test @Config(sdk = [30], shadows = [GlyphOutlines::class])
    fun overlappingLegacyRunsCompositeSeparately() {
        val font = android.graphics.fonts.Font.Builder(java.io.File("../../../apps/canvas-gallery/assets/ExposureSansOriginal03-Regular.ttf")).build()
        val run = intArrayOf(9, 1, f(12), 0x80000000.toInt(), 0, 1, 36, f(5), f(5))
        val ops = identity + run + run
        val bitmap = Bitmap.createBitmap(24, 24, Bitmap.Config.ARGB_8888)
        Player(mapOf(1 to font)).apply { width = 24; height = 24 }.replay(Canvas(bitmap), IntBuffer.wrap(ops), 0, ops.size)
        assertEquals(192, Color.alpha(bitmap.getPixel(7, 7)))
    }

    @Test @Config(sdk = [30], shadows = [GlyphOutlines::class])
    fun legacyGlyphCacheReusesAlphaMaskAcrossColorsAndFallsBackWhenNeeded() {
        LegacyGlyphs.clearRastersForTest()
        val font = android.graphics.fonts.Font.Builder(java.io.File("../../../apps/canvas-gallery/assets/ExposureSansOriginal03-Regular.ttf")).build()
        val scaled = intArrayOf(1, f(2), 0, 0, f(2), f(4), f(6))
        val red = intArrayOf(9, 1, f(10), Color.RED, 0, 1, 36, f(1), f(1))
        val blue = intArrayOf(9, 1, f(10), Color.BLUE, (-0f).toRawBits(), 2, 36, f(14), f(1), 99, f(20), f(1))
        val ops = scaled + red + blue
        val bitmap = Bitmap.createBitmap(64, 48, Bitmap.Config.ARGB_8888)
        Player(mapOf(1 to font)).apply { width = 64; height = 48 }.replay(Canvas(bitmap), IntBuffer.wrap(ops), 0, ops.size)
        // One immutable ALPHA_8 mask, made once, serves both colours and both +0f / -0f skew; the colour glyph
        // restores the matrix.
        assertEquals(1, LegacyGlyphs.rasterCountForTest())
        assertEquals(1, LegacyGlyphs.rastersMadeForTest)
        assertFalse(LegacyGlyphs.anyMutableRasterForTest())
        assertEquals(Color.RED, bitmap.getPixel(8, 10))
        assertEquals(Color.BLUE, bitmap.getPixel(34, 10))
        assertEquals(Color.GREEN, bitmap.getPixel(48, 12))

        // Rotated, blurred, and oversized runs fall back to Path without caching a raster.
        LegacyGlyphs.clearRastersForTest()
        val rotated = intArrayOf(1, 0, f(1), f(-1), 0, f(20), f(2))
        val blurred = intArrayOf(44, f(2)) + intArrayOf(9, 1, f(10), Color.GREEN, 0, 1, 36, f(2), f(2))
        val oversized = intArrayOf(9, 1, f(160), Color.BLACK, 0, 1, 36, f(32), f(0))
        val fallbackOps = rotated + red + identity + blurred + oversized
        val fb = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
        Player(mapOf(1 to font)).apply { width = 64; height = 64 }.replay(Canvas(fb), IntBuffer.wrap(fallbackOps), 0, fallbackOps.size)
        assertEquals(0, LegacyGlyphs.rasterCountForTest())
        assertEquals(Color.RED, fb.getPixel(18, 5))
        assertTrue(Color.green(fb.getPixel(4, 4)) > 0)
        assertEquals(Color.BLACK, fb.getPixel(35, 5))
    }

    @Test @Config(sdk = [30], shadows = [GlyphOutlines::class])
    fun legacyGlyphMaskMatchesItsOutlineUnderUnequalScaleAndSkew() {
        LegacyGlyphs.clearRastersForTest()
        val font = android.graphics.fonts.Font.Builder(java.io.File("../../../apps/canvas-gallery/assets/ExposureSansOriginal03-Regular.ttf")).build()
        val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply { textSize = 16f; textSkewX = -0.25f }
        val scale = android.graphics.Matrix().apply { setScale(2f, 1f) }
        fun render(asked: android.graphics.Matrix): Bitmap {
            val bitmap = Bitmap.createBitmap(64, 32, Bitmap.Config.ARGB_8888)
            val c = Canvas(bitmap)
            c.setMatrix(scale)
            LegacyGlyphs.draw(c, intArrayOf(36), floatArrayOf(4f, 4f), 1, font, paint, asked)
            return bitmap
        }
        // A matrix the mask refuses sends the glyph to its outline; the canvas draws through `scale` either way.
        val outline = render(android.graphics.Matrix(scale).apply { postSkew(1e-6f, 0f) })
        assertEquals(0, LegacyGlyphs.rasterCountForTest())
        val mask = render(scale)
        assertEquals(1, LegacyGlyphs.rasterCountForTest())
        var worst = 0
        for (y in 0 until 32) for (x in 0 until 64) {
            worst = maxOf(worst, Math.abs(Color.alpha(outline.getPixel(x, y)) - Color.alpha(mask.getPixel(x, y))))
        }
        assertTrue("the mask differs from the outline by alpha $worst", worst <= 8)
        assertTrue("the glyph drew nothing", (0 until 64).any { x -> (0 until 32).any { y -> Color.alpha(mask.getPixel(x, y)) > 200 } })
    }

    @Test fun nestedScrollPortsClipIndependentlyAndRevealWhenOuterScrolls() {
        val outer = RenderNode("outer").apply { setClipToBounds(false) }
        val inner = RenderNode("inner").apply { setClipToBounds(false) }
        val innerRow = RenderNode("innerRow").apply {
            setPosition(0, 0, 60, 40)
            beginRecording().drawColor(Color.GREEN)
            endRecording()
        }
        val recorded = ArrayList<Int>()
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            group = { id -> if (id == 1) outer else inner }
            row = { innerRow }
            onGroupRecorded = { recorded.add(it) }
        }
        fun clip(x: Int, y: Int, w: Int, h: Int) = intArrayOf(4, f(x), f(y), f(w), f(h)) + IntArray(8)
        // Outer viewport is (0, 0, 100, 100). Inner port is (10, 40, 80, 100), extending to y=140
        // past outer's bottom; its row sits at y=105 (initially below outer, inside inner's port).
        val ops = identity + clip(0, 0, 100, 100) + intArrayOf(20, 1) +
            identity + clip(10, 40, 80, 100) + intArrayOf(20, 2) +
            intArrayOf(17, 9, f(15), f(105)) + intArrayOf(21, 6, 21, 6)
        val page = RenderNode("page").apply { setPosition(0, 0, 100, 100) }
        player.replay(page.beginRecording(), IntBuffer.wrap(ops), 0, ops.size)
        page.endRecording()
        assertEquals(listOf(1, 2), recorded)

        // Initially y=105 is below outer's clip (y=100), so pixel (25, 80) is transparent.
        pixels(page) { assertEquals(Color.TRANSPARENT, it.getPixel(25, 80)) }

        // Scrolling outer up by 40 px brings inner's port (y=40..140 -> 0..100) and row (y=105 -> 65) into view.
        // If inner's scrollPort had been clamped by outer's clip, y=65..99 would be blank.
        outer.translationY = -40f
        pixels(page) {
            assertEquals(Color.GREEN, it.getPixel(25, 75))
            assertEquals(Color.TRANSPARENT, it.getPixel(5, 75))
        }

        // Scrolling inner down moves the row past inner's bottom clip without damaging outer.
        inner.translationY = -50f
        pixels(page) {
            assertEquals(Color.GREEN, it.getPixel(25, 25))
            assertEquals(Color.TRANSPARENT, it.getPixel(25, 75))
        }

        // Backdrop reuse skips the nested 20/21 pair cleanly without re-recording either group.
        recorded.clear()
        val withBackdrop = ops + identity + blur(60)
        player.replay(page.beginRecording(), IntBuffer.wrap(withBackdrop), 0, withBackdrop.size)
        page.endRecording()
        assertEquals(listOf(1, 2), recorded)
    }

    @Test fun nestedGroupsComposeOriginsForHostedViews() {
        val graph = PaintedOrigins().apply { tracksFrames = true }
        val outer = RenderNode("outer").apply { setClipToBounds(false) }
        val inner = RenderNode("inner").apply { setClipToBounds(false) }
        val hosted = RenderNode("hosted").apply { setPosition(0, 0, 40, 20) }
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            origins = graph
            group = { id -> if (id == 1) outer else inner }
            native = { hosted }
        }
        fun clip(x: Int, y: Int, w: Int, h: Int) = intArrayOf(4, f(x), f(y), f(w), f(h)) + IntArray(8)
        // Hosted view at y=110..130 inside inner port y=80..140 (beyond outer's 100px height).
        val draw = intArrayOf(28, 1, 1, f(10), f(110), f(40), f(20)) + IntArray(9)
        val ops = identity + clip(0, 0, 100, 100) + intArrayOf(20, 1) +
            identity + clip(5, 80, 90, 60) + intArrayOf(20, 2) +
            identity + draw + intArrayOf(21, 6, 21, 6)
        val root = RenderNode("root").apply { setPosition(0, 0, 100, 100) }
        player.replay(root.beginRecording(), IntBuffer.wrap(ops), 0, ops.size)
        root.endRecording()
        // Initially below outer viewport (100px): visible rect is empty.
        val m = android.graphics.Matrix()
        val vis = RectF(0f, 0f, 40f, 20f)
        assertTrue(graph.transform(hosted, m, vis))
        assertTrue(vis.isEmpty)
        // Translating outer up by 40px brings inner's port to y=40..100 and hosted view to y=70..90.
        graph.translate(outer, 0f, -40f)
        graph.translate(inner, 0f, -10f)
        vis.set(0f, 0f, 40f, 20f)
        assertTrue(graph.transform(hosted, m, vis))
        assertEquals(RectF(10f, 60f, 50f, 80f), vis)
        val pt = floatArrayOf(0f, 0f)
        m.mapPoints(pt)
        assertEquals(10f, pt[0], 0.5f)
        assertEquals(60f, pt[1], 0.5f)
    }

    /** #2963: a kept row's coordinates are shifted by ROW_PAD (+138px at 460 dpi), so an opacity group holding
     * a picture slot (op 23) or unmeasured op (op 29) must never fall back to the viewport window's bounds. */
    @Test fun keptRowOpacityLayerWithSlotOrUnmeasuredOpIsNotClippedToViewportWindow() {
        val rowNode = RenderNode("row").apply { setPosition(0, 0, 1356, 383); setClipToBounds(true) }
        val boundedSlot = RenderNode("slot").apply { setPosition(0, 0, 1356, 383); setClipToBounds(true) }
        val unboundedSlot = RenderNode("slot").apply { setPosition(0, 0, 1 shl 14, 1 shl 14); setClipToBounds(false) }
        val drawRight = intArrayOf(2, Color.BLUE, f(1024), f(150), f(136), f(60)) + IntArray(8)
        val withSlot = identity + intArrayOf(7, 0.9f.toRawBits(), 23, 1) + drawRight + intArrayOf(6)
        val withLayer = identity + intArrayOf(7, 0.9f.toRawBits(), 29, 1) + drawRight + intArrayOf(6)

        fun capture(ops: IntArray, slotNode: RenderNode?, into: RenderNode?, inGroup: Boolean = false): RectF? {
            var seen: RectF? = null
            val canvas = object : Canvas(Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888)) {
                override fun saveLayerAlpha(rect: RectF?, alpha: Int): Int {
                    seen = rect?.let(::RectF)
                    return super.saveLayerAlpha(rect, alpha)
                }
                override fun drawRenderNode(node: RenderNode) {}
            }
            Player(emptyMap()).apply {
                width = 1080; height = 2400; window.set(0f, 0f, 1080f, 2400f)
                slot = { slotNode }
            }.replay(canvas, IntBuffer.wrap(ops), 0, ops.size, into = into, inGroup = inGroup)
            return seen
        }

        // Bounded slot in a kept row measures the slot + trailing content (1356 wide, well past window.right 1080).
        val measured = capture(withSlot, boundedSlot, rowNode)
        assertTrue("expected row-wide bounds, got $measured", measured != null && measured.right >= 1356f)

        // Unbounded slot or animated layer ref in a kept row returns null (delegating to rowNode's own clip), never window (1081).
        assertEquals(null, capture(withSlot, unboundedSlot, rowNode))
        assertEquals(null, capture(withLayer, boundedSlot, rowNode))

        // Inside a scroll group, an opacity group wrapping a kept row (op 17) below y=2400 measures the row itself.
        val tallRow = RenderNode("tall").apply { setPosition(0, 0, 1080, 200) }
        val groupOps = identity + intArrayOf(7, 0.8f.toRawBits(), 17, 1, f(0), f(3000), 6)
        var groupBounds: RectF? = null
        val groupCanvas = object : Canvas(Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888)) {
            override fun saveLayerAlpha(rect: RectF?, alpha: Int): Int {
                groupBounds = rect?.let(::RectF)
                return super.saveLayerAlpha(rect, alpha)
            }
            override fun drawRenderNode(node: RenderNode) {}
        }
        Player(emptyMap()).apply {
            width = 1080; height = 2400; window.set(0f, 0f, 1080f, 2400f)
            row = { if (it == 1) tallRow else null }
        }.replay(groupCanvas, IntBuffer.wrap(groupOps), 0, groupOps.size, inGroup = true)
        assertTrue("expected scrolled row bounds, got $groupBounds", groupBounds != null && groupBounds!!.top <= 3000f && groupBounds!!.bottom >= 3200f)

        // Bounds skips shared definitions (op 50/51) and bounds clipped layer/group refs by their enclosing clip.
        val clip = intArrayOf(4, f(10), f(20), f(300), f(100)) + IntArray(8)
        val clipped = identity + clip + intArrayOf(50, 1, 0, 29, 7, 20, 3, 29, 9, 21, 6)
        val out = RectF()
        assertTrue(Bounds().measure(IntBuffer.wrap(clipped), 0, clipped.size, out))
        assertEquals(RectF(8f, 18f, 312f, 122f), out)
    }

    @Test fun partialGroupRecordKeepsHostedViewBeyondNominalHeightAndRespectsClipPath() {
        val graph = PaintedOrigins().apply { tracksFrames = true }
        val groupNode = RenderNode("group").apply { setClipToBounds(false); setPosition(0, 0, 100, 100) }
        val hosted = RenderNode("hosted").apply { setPosition(0, 0, 40, 20) }
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            origins = graph
            group = { groupNode }
            native = { hosted }
        }
        fun clip(x: Int, y: Int, w: Int, h: Int) = intArrayOf(4, f(x), f(y), f(w), f(h)) + IntArray(8)
        // A rectangular CLIP_PATH (op 5) covering x=15..85, y=100..150 (below the 100px nominal height).
        val clipPath = intArrayOf(
            5, 0, 5,
            0, f(15), f(100),
            1, f(85), f(100),
            1, f(85), f(150),
            1, f(15), f(150),
            4,
        )
        val draw = intArrayOf(28, 1, 1, f(10), f(110), f(40), f(20)) + IntArray(9)
        val ops = identity + clip(0, 0, 100, 100) + intArrayOf(20, 1) +
            identity + clipPath + draw + intArrayOf(6, 21, 6)
        val root = RenderNode("root").apply { setPosition(0, 0, 100, 100) }
        val buf = IntBuffer.wrap(ops)
        player.replay(root.beginRecording(), buf, 0, ops.size)
        root.endRecording()

        // Re-record only the group body via recordGroup (partial replay with empty openGroups).
        val bodyStart = identity.size + 13 + 2
        val bodyEnd = ops.size - 2
        player.recordGroup(buf, intArrayOf(1, bodyStart, bodyEnd), groupNode)

        // Translate the group up by 60px: hosted view moves to (10..50, 50..70) and CLIP_PATH clips its left at x=15.
        graph.translate(groupNode, 0f, -60f)
        val m = android.graphics.Matrix()
        val vis = RectF(0f, 0f, 40f, 20f)
        assertTrue(graph.transform(hosted, m, vis))
        assertEquals(RectF(15f, 50f, 50f, 70f), vis)
    }
}
