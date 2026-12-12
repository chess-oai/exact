package dev.exact.canvas

import android.graphics.RenderNode
import java.nio.IntBuffer
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Offsets in points and the opacity exact2's engine gives there, for `scroll-bound-tracks.ops`
 * (lower_timeline_tests.rs's `SAMPLES`). */
private val SCROLL_BOUND_SAMPLES = listOf(
    0f to 0.2f, 150f to 0.2f, 200f to 0.30333f, 250f to 0.76578f, 300f to 1f, 420f to 1f,
)

/** [x] as op 31's two words for a double, low word first. */
internal fun doubleWords(x: Double): IntArray {
    val bits = x.toRawBits()
    return intArrayOf(bits.toInt(), (bits ushr 32).toInt())
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LayersTest {
    private val matrix = intArrayOf(1, 1f.toRawBits(), 0, 0, 1f.toRawBits(), 0, 0)
    private val background = intArrayOf(2, 0xff0000ff.toInt(), 0, 0, 100f.toRawBits(), 100f.toRawBits()) + IntArray(8)
    private val glyphs = intArrayOf(9, 1, 16f.toRawBits(), 0xff0000ff.toInt(), 0, 1, 42, 0, 16f.toRawBits())
    /** An op 30 body: a matrix, pivot, base and dash word (-1), then the drawing. */
    private val layerWords = intArrayOf(
        1f.toRawBits(), 0, 0, 0, 1f.toRawBits(), 0, 0, 0,
        1f.toRawBits(), 0, 0, 0, 1f.toRawBits(), 0, 0, 1f.toRawBits(), -1,
    ) + background

    @Test fun colorTransitionsReachTheBackgroundAndTextInsideAPathClip() {
        // The issue's triangle, including the path's own matrix before the drawing's matrix.
        val triangle = intArrayOf(5, 0, 4, 0, 0, 0, 1, 100f.toRawBits(), 0, 1, 0, 100f.toRawBits(), 3)
        val prefix = matrix + triangle + matrix
        val words = prefix + background + glyphs + glyphs + intArrayOf(6)
        val visited = ArrayList<Int>()
        Structure().walkColorLayer(words) { visited.add(it) }
        assertEquals(listOf(0, matrix.size, matrix.size + triangle.size, prefix.size,
            prefix.size + background.size, prefix.size + background.size + glyphs.size, words.lastIndex), visited)
    }

    @Test fun colorTransitionsTraverseClipUnionsMasksAndImageTint() {
        val union = intArrayOf(45, 10, 2, 0, 2, 0, 0, 0, 3, 1, 1, 3)
        val mask = intArrayOf(46)
        val tint = intArrayOf(47, 0xff123456.toInt())
        for (op in listOf(union, mask, tint)) {
            val words = matrix + op + background + glyphs
            val visited = ArrayList<Int>()
            Structure().walkColorLayer(words) { visited.add(it) }
            assertEquals("op ${op[0]}", listOf(0, matrix.size, matrix.size + op.size,
                matrix.size + op.size + background.size), visited)
        }
    }

    @Test fun anUnknownOpStopsRecoloringAndRemainsVisibleToTheGlyphOnlyCheck() {
        val words = matrix + glyphs + intArrayOf(99) + background
        val visited = ArrayList<Int>()
        Structure().walkColorLayer(words) { visited.add(it) }
        assertEquals(listOf(0, matrix.size, matrix.size + glyphs.size), visited)
    }

    @Test fun linearHoldsTheSecondOutputBeforeDuplicateFirstInputs() {
        // linear(0 25%, 1 25%, 1), as Chrome and motion/src/easing.rs evaluate it.
        val stops = floatArrayOf(0.25f, 0f, 0.25f, 1f, 1f, 1f)
        assertEquals(1.0, Layers.piecewise(stops, 0.1), 1e-9)
    }

    @Test fun linearExtrapolatesBeforeAndAfterTwoStops() {
        // linear(0 25%, 1 75%).
        val stops = floatArrayOf(0.25f, 0f, 0.75f, 1f)
        assertEquals(-0.5, Layers.piecewise(stops, 0.0), 1e-9)
        assertEquals(1.5, Layers.piecewise(stops, 1.0), 1e-9)
    }

    @Test fun linearUsesTheLastOutputAtEachSharedInput() {
        val stops = floatArrayOf(
            0.25f, 0f, 0.25f, 1f, 0.25f, 2f,
            0.5f, 3f, 0.5f, 4f,
            0.75f, 5f, 0.75f, 6f,
        )
        assertEquals(2.0, Layers.piecewise(stops, 0.25), 1e-9)
        assertEquals(4.0, Layers.piecewise(stops, 0.5), 1e-9)
        assertEquals(6.0, Layers.piecewise(stops, 0.75), 1e-9)
        assertEquals(2.5, Layers.piecewise(stops, 0.375), 1e-9)
        assertEquals(4.5, Layers.piecewise(stops, 0.625), 1e-9)
        assertEquals(1.0, Layers.piecewise(stops, 0.0), 1e-9)
        assertEquals(6.0, Layers.piecewise(stops, 1.0), 1e-9)
    }

    @Test fun linearExtrapolatesUsingEachOuterSegment() {
        val stops = floatArrayOf(0.25f, 1f, 0.5f, 2f, 0.75f, 4f)
        assertEquals(0.0, Layers.piecewise(stops, 0.0), 1e-9)
        assertEquals(6.0, Layers.piecewise(stops, 1.0), 1e-9)
        assertEquals(1.5, Layers.piecewise(stops, 0.375), 1e-9)
        assertEquals(3.0, Layers.piecewise(stops, 0.625), 1e-9)
    }

    @Test fun linearWithAllInputsEqualHoldsTheSecondThenTheLastOutput() {
        val stops = floatArrayOf(0.5f, 1f, 0.5f, 2f, 0.5f, 3f)
        assertEquals(2.0, Layers.piecewise(stops, 0.0), 1e-9)
        assertEquals(3.0, Layers.piecewise(stops, 0.5), 1e-9)
        assertEquals(3.0, Layers.piecewise(stops, 1.0), 1e-9)
    }

    @Test fun linearWithNoStopsPreservesTheInput() {
        for (input in listOf(0.0, 0.25, 1.0)) {
            assertEquals(input, Layers.piecewise(floatArrayOf(), input), 1e-9)
        }
    }

    @Test fun linearWithOneStopHoldsItsOutput() {
        val stops = floatArrayOf(0.5f, 2f)
        for (input in listOf(0.0, 0.5, 1.0)) {
            assertEquals(2.0, Layers.piecewise(stops, input), 1e-9)
        }
    }

    @Test fun scaleTracksKeepBothAxesIncludingAFlipAndCollapse() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        layers.set(7, IntBuffer.wrap(layerWords), 0, layerWords.size)
        fun track(code: Int, from: Float, to: Float) = intArrayOf(
            code, 0, 0, 0, 0, 1f.toRawBits(), 1f.toRawBits(), 0, 3, 0, 2,
            0, from.toRawBits(), 0, 1f.toRawBits(), to.toRawBits(), 0)
        val words = track(3, 1f, -1f) + track(17, 0.5f, 0f)
        layers.tracks(7, IntBuffer.wrap(words), 0, words.size)
        layers.sample(500_000_000L)
        assertEquals(0f, layers.node(7).scaleX, 0f)
        assertEquals(0.25f, layers.node(7).scaleY, 0f)
        layers.sample(1_000_000_000L)
        assertEquals(-1f, layers.node(7).scaleX, 0f)
        assertEquals(0f, layers.node(7).scaleY, 0f)
    }

    @Test fun aLayerThatLostItsDrawingIsRecordedAgainAsItIsDrawn() {
        var recorded = 0
        val layers = Layers({ node, _, _, _, _, _ -> recorded++; node.beginRecording(); node.endRecording() })
        val node = layers.node(7)
        layers.set(7, IntBuffer.wrap(layerWords), 0, layerWords.size)
        node.beginRecording(); node.endRecording()
        // Its drawing rows freed before another drew it: HWUI let the node go, and exact2 sends op 30 only on change.
        node.discardDisplayList()
        assertFalse(node.hasDisplayList())
        assertSame(node, layers.drawn(7))
        assertTrue(node.hasDisplayList())
        assertEquals(1, recorded)
        layers.drawn(7)
        assertEquals("a live node is not recorded again", 1, recorded)
    }

    @Test fun aLayerLostInsideAnothersRefillIsRecordedAfterIt() {
        // The outer's re-recording draws the inner (op 29): the inner's refill waits, not nested into the same replay.
        val order = ArrayList<Int>()
        lateinit var layers: Layers
        var inner: RenderNode? = null
        layers = Layers({ node, _, _, _, _, _ ->
            val id = if (node === inner) 2 else 1
            order.add(id)
            node.beginRecording(); node.endRecording()
            if (id == 1) { assertSame(inner, layers.drawn(2)); assertFalse(inner!!.hasDisplayList()) }
        })
        val outer = layers.node(1); inner = layers.node(2)
        layers.set(1, IntBuffer.wrap(layerWords), 0, layerWords.size)
        layers.set(2, IntBuffer.wrap(layerWords), 0, layerWords.size)
        outer.beginRecording(); outer.endRecording()
        inner!!.beginRecording(); inner!!.endRecording()
        outer.discardDisplayList(); inner!!.discardDisplayList()
        assertSame(outer, layers.drawn(1))
        assertEquals(listOf(1, 2), order)
        assertTrue(inner!!.hasDisplayList())
    }

    @Test fun aLayerLostInsideADashPhasesRecordingIsRecordedAfterIt() {
        // A dash phase records the outer again through the same Player a refill uses: the inner waits for it too.
        val order = ArrayList<Int>()
        lateinit var layers: Layers
        lateinit var inner: RenderNode
        layers = Layers({ node, _, _, _, _, _ ->
            val id = if (node === inner) 2 else 1
            order.add(id)
            node.beginRecording(); node.endRecording()
            if (id == 1) assertFalse(layers.drawn(2)!!.hasDisplayList())
        })
        val outer = layers.node(1); inner = layers.node(2)
        // Path units per dash offset unit (word 14), and the word its phase is written to (word 16).
        val dashed = layerWords.copyOf().also { it[14] = 1f.toRawBits(); it[16] = 2 }
        layers.set(1, IntBuffer.wrap(dashed), 0, dashed.size)
        layers.set(2, IntBuffer.wrap(layerWords), 0, layerWords.size)
        outer.beginRecording(); outer.endRecording()
        inner.beginRecording(); inner.endRecording()
        inner.discardDisplayList()
        // The dash offset from 0 to 10 over a second, both fills.
        val track = intArrayOf(6, 0, 0, 0, 0, 1f.toRawBits(), 1f.toRawBits(), 0, 3, 0, 2, 0, 0, 0, 1f.toRawBits(), 10f.toRawBits(), 0)
        layers.tracks(1, IntBuffer.wrap(track), 0, track.size)
        layers.clock(0, 0)
        layers.sample(500_000_000L)
        assertEquals(listOf(1, 2), order)
        assertTrue(inner.hasDisplayList())
    }

    @Test fun anUnsetOrFreedLayerRefillsNothing() {
        var recorded = 0
        val layers = Layers({ node, _, _, _, _, _ -> recorded++; node.beginRecording(); node.endRecording() })
        val unset = layers.node(3)   // an op 29 before its op 30 in one stream: nothing kept to record again
        assertSame(unset, layers.drawn(3))
        assertFalse(unset.hasDisplayList())
        assertEquals(0, recorded)
        layers.set(4, IntBuffer.wrap(layerWords), 0, layerWords.size)
        layers.free(4); layers.flush { }
        assertNull(layers.drawn(4))
        assertEquals(0, recorded)
    }

    @Test fun aRowDrawingALayerRefillsDiscardedLayerNestedLayerAndSlots() {
        val recorded = ArrayList<Int>()
        val refilledSlots = ArrayList<Int>()
        var child: RenderNode? = null
        val layers = Layers({ node, _, _, _, _, _ ->
            recorded.add(if (node === child) 2 else 1)
            node.beginRecording(); node.endRecording()
        })
        val parent = layers.node(1); child = layers.node(2)
        // Outer layer draws child layer 2 via op 29.
        val parentWords = identityLayer() + intArrayOf(29, 2)
        layers.set(1, IntBuffer.wrap(parentWords), 0, parentWords.size)
        layers.set(2, IntBuffer.wrap(layerWords), 0, layerWords.size)
        parent.beginRecording(); parent.endRecording()
        child!!.beginRecording(); child!!.endRecording()
        layers.inRow(1, 10)
        layers.inRow(1, 20)
        // Row 10 frees and HWUI discards both layers before row 20 (already recorded) is drawn.
        layers.rowGone(10)
        parent.discardDisplayList(); child!!.discardDisplayList()
        assertFalse(parent.hasDisplayList()); assertFalse(child!!.hasDisplayList())
        layers.refill(20) { refilledSlots.add(it) }
        assertTrue(parent.hasDisplayList()); assertTrue(child!!.hasDisplayList())
        assertEquals(listOf(1, 2), recorded)
        assertEquals(listOf(1, 2), refilledSlots)
        // A second draw when display lists are live does not re-record layers, while still checking layer slots.
        refilledSlots.clear()
        layers.refill(20) { refilledSlots.add(it) }
        assertEquals(listOf(1, 2), recorded)
        assertEquals(listOf(1, 2), refilledSlots)
        // Once row 20 is also freed, refilling it does nothing.
        layers.rowGone(20)
        parent.discardDisplayList()
        layers.refill(20) { refilledSlots.add(it) }
        assertFalse(parent.hasDisplayList())
    }

    private fun identityLayer(
        dashWord: Int = -1,
        tx: Float = 0f,
        alpha: Float = 1f,
        scaleY: Float = 1f,
        drawing: IntArray = background,
    ) = intArrayOf(
        1f.toRawBits(), 0, 0, 0, 1f.toRawBits(), 0, 0, 0,
        tx.toRawBits(), 0, 1f.toRawBits(), 0, alpha.toRawBits(), 0, 1f.toRawBits(), scaleY.toRawBits(), dashWord,
    ) + drawing

    private fun simpleTrack(
        code: Int,
        from: Float,
        to: Float,
        iterations: Float = 1f,
        fill: Int = 3,
        held: Boolean = false,
        hold: Float = 0f,
    ) = intArrayOf(
        code, 0, if (held) 1 else 0, hold.toRawBits(), 0, 1f.toRawBits(), iterations.toRawBits(), 0, fill, 0, 2,
        0, from.toRawBits(), 0, 1f.toRawBits(), to.toRawBits(), 0,
    )

    @Test fun transformEndsWhileOpacityContinuesResetsNodeTransformToBase() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val both = simpleTrack(0, 1f, 0.5f, Float.POSITIVE_INFINITY) + simpleTrack(1, 0f, 100f)
        layers.tracks(7, IntBuffer.wrap(both), 0, both.size)
        assertTrue(layers.sample(500_000_000L))
        assertEquals(50f, layers.node(7).translationX, 1e-3f)
        assertEquals(0.75f, layers.node(7).alpha, 1e-3f)

        // Transform track ends while opacity keeps running; node transform resets to base and opacity stays live.
        val opacityOnly = simpleTrack(0, 1f, 0.5f, Float.POSITIVE_INFINITY)
        layers.tracks(7, IntBuffer.wrap(opacityOnly), 0, opacityOnly.size)
        assertTrue(layers.sample(600_000_000L))
        assertTrue(layers.playing())
        assertEquals(0f, layers.node(7).translationX, 1e-3f)
        assertEquals(0.7f, layers.node(7).alpha, 1e-3f)
    }

    @Test fun emptyTrackUpdateResetsAlphaTransformColorDashAndCompositingLayer() {
        val seen = ArrayList<IntArray>()
        val layers = Layers({ _, words, _, _, _, _ -> seen.add(words.copyOf()) })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.place(7, android.graphics.Rect(0, 0, 100, 100))
        layers.clock(0, 0)
        val playing = simpleTrack(0, 1f, 0.2f) + simpleTrack(3, 1f, 2f) + simpleTrack(17, 1f, 2.5f)
        layers.tracks(7, IntBuffer.wrap(playing), 0, playing.size)
        assertTrue(layers.sample(500_000_000L))
        assertEquals(0.6f, layers.node(7).alpha, 1e-3f)
        assertEquals(1.5f, layers.node(7).scaleX, 1e-3f)
        assertEquals(1.75f, layers.node(7).scaleY, 1e-3f)
        assertTrue(layers.node(7).useCompositingLayer)

        // Move-tracks clears every track without repainting the layer.
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        assertTrue(layers.playing())
        assertFalse(layers.sample(600_000_000L))
        assertEquals(1f, layers.node(7).alpha, 1e-3f)
        assertEquals(1f, layers.node(7).scaleX, 1e-3f)
        assertEquals(1f, layers.node(7).scaleY, 1e-3f)
        assertFalse(layers.node(7).useCompositingLayer)
        assertFalse(layers.playing())

        // Colour layer resets back to target background colour on empty tracks.
        val colorWords = identityLayer(dashWord = -2)
        layers.set(8, IntBuffer.wrap(colorWords), 0, colorWords.size)
        val colorTracks = simpleTrack(13, 0f, 255f) + simpleTrack(14, 0f, 0f) + simpleTrack(15, 0f, 0f) + simpleTrack(16, 255f, 255f)
        layers.tracks(8, IntBuffer.wrap(colorTracks), 0, colorTracks.size)
        layers.sample(500_000_000L)
        assertNotEquals(0xff0000ff.toInt(), seen.last()[1])
        layers.tracks(8, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.sample(600_000_000L)
        assertEquals(0xff0000ff.toInt(), seen.last()[1])

        // Dash layer restores its resting dash phase on empty tracks and when a fill:none track finishes.
        val dashDrawing = background.copyOf().also { it[2] = 4f.toRawBits() }
        val dashWords = identityLayer(dashWord = 2, drawing = dashDrawing)
        layers.set(9, IntBuffer.wrap(dashWords), 0, dashWords.size)
        val dashTrack = simpleTrack(6, 0f, 20f, fill = 0)
        layers.tracks(9, IntBuffer.wrap(dashTrack), 0, dashTrack.size)
        layers.sample(500_000_000L)
        assertEquals(10f, Float.fromBits(seen.last()[2]), 1e-3f)
        layers.sample(2_000_000_000L)
        assertEquals(4f, Float.fromBits(seen.last()[2]), 1e-3f)
        layers.tracks(9, IntBuffer.wrap(dashTrack), 0, dashTrack.size)
        layers.sample(500_000_000L)
        assertEquals(10f, Float.fromBits(seen.last()[2]), 1e-3f)
        layers.tracks(9, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.sample(600_000_000L)
        assertEquals(4f, Float.fromBits(seen.last()[2]), 1e-3f)
    }

    @Test fun pendingResetSurvivesSetAndRepeatedEmptyTracks() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val opacity = simpleTrack(0, 1f, 0.2f)
        layers.tracks(7, IntBuffer.wrap(opacity), 0, opacity.size)
        layers.sample(500_000_000L)
        assertEquals(0.6f, layers.node(7).alpha, 1e-3f)

        // Clearing tracks followed by a repeated empty tracks() and a set() before sample() must not drop the reset.
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        assertTrue(layers.playing())
        layers.sample(600_000_000L)
        assertEquals(1f, layers.node(7).alpha, 1e-3f)

        // After a prior transform settled with non-zero base, a later set() updating base must sync the node.
        val shifted = identityLayer(tx = 20f)
        layers.set(8, IntBuffer.wrap(shifted), 0, shifted.size)
        val move = simpleTrack(1, 0f, 40f)
        layers.tracks(8, IntBuffer.wrap(move), 0, move.size)
        layers.sample(500_000_000L)
        layers.tracks(8, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.sample(600_000_000L)
        assertEquals(20f, layers.node(8).translationX, 1e-3f)
        layers.set(8, IntBuffer.wrap(words), 0, words.size)
        assertTrue(layers.playing())
        layers.sample(700_000_000L)
        assertEquals(0f, layers.node(8).translationX, 1e-3f)
    }

    @Test fun aDashWordPastTheDrawingIsNotWritten() {
        var recorded = 0
        val layers = Layers({ _, _, _, _, _, _ -> recorded++ })
        val words = identityLayer(dashWord = background.size, alpha = 0.5f)
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val dash = simpleTrack(6, 0f, 20f)
        layers.tracks(7, IntBuffer.wrap(dash), 0, dash.size)
        layers.sample(500_000_000L)
        assertEquals(0.5f, layers.node(7).alpha, 1e-3f)
        assertEquals(0, recorded)
    }

    @Test fun aNewLayerWithoutTracksShowsItsBaseTransform() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer(scaleY = 0.5f)
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        assertTrue(layers.playing())
        layers.sample(0L)
        assertEquals(0.5f, layers.node(7).scaleY, 0f)
        assertFalse(layers.playing())
    }

    @Test fun colourTracksEndingLeaveEachTextRunItsOwnColour() {
        val seen = ArrayList<IntArray>()
        val layers = Layers({ _, words, _, _, _, _ -> seen.add(words.copyOf()) })
        fun run(color: Int) = intArrayOf(9, 0, 14f.toRawBits(), color, 0, 0)
        val red = 0xffff0000.toInt(); val blue = 0xff0000ff.toInt(); val green = 0xff00ff00.toInt()
        val words = identityLayer(dashWord = -2, drawing = background + run(red) + run(blue))
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        fun colour(first: Int, from: Float, to: Float) =
            simpleTrack(first, 0f, 0f) + simpleTrack(first + 1, from, to) + simpleTrack(first + 2, 0f, 0f) +
                simpleTrack(first + 3, 255f, 255f)
        fun runs() = seen.last().let { listOf(it[background.size + 3], it[background.size + 9]) }

        // A background transition leaves the runs as they are.
        val backgroundTracks = colour(13, 0f, 255f)
        layers.tracks(7, IntBuffer.wrap(backgroundTracks), 0, backgroundTracks.size)
        layers.sample(500_000_000L)
        assertEquals(listOf(red, blue), runs())
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.sample(600_000_000L)
        assertEquals(blue, seen.last()[1])
        assertEquals(listOf(red, blue), runs())

        // A text colour transition sets every run, and each takes its own back when it ends.
        val textTracks = colour(9, 255f, 255f)
        layers.tracks(7, IntBuffer.wrap(textTracks), 0, textTracks.size)
        layers.sample(700_000_000L)
        assertEquals(listOf(green, green), runs())
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        layers.sample(800_000_000L)
        assertEquals(listOf(red, blue), runs())
    }

    @Test fun settledForwardsAndHeldTracksReportNotPlaying() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        layers.set(7, IntBuffer.wrap(layerWords), 0, layerWords.size)
        layers.clock(0, 0)
        val forwards = simpleTrack(0, 0f, 0.5f, fill = 1)
        layers.tracks(7, IntBuffer.wrap(forwards), 0, forwards.size)
        assertTrue(layers.playing())
        assertTrue(layers.sample(500_000_000L))
        assertEquals(0.25f, layers.node(7).alpha, 1e-3f)
        assertTrue(layers.playing())
        // Sampled at its end, it shows its last value and asks for no further frame.
        assertFalse(layers.sample(1_000_000_000L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-3f)
        assertFalse(layers.playing())

        // A held track samples once and settles immediately without requesting another frame.
        val held = simpleTrack(0, 0f, 1f, held = true, hold = 0.4f)
        layers.tracks(7, IntBuffer.wrap(held), 0, held.size)
        assertTrue(layers.playing())
        assertFalse(layers.sample(2_500_000_000L))
        assertEquals(0.4f, layers.node(7).alpha, 1e-3f)
        assertFalse(layers.playing())
    }

    @Test fun aTrackAtItsEndShowsTheLastOfItsKeyframesThere() {
        // `from` 0, `to` 0.2 eased in, then a last `to` 0.9, held at its end: exact2's engine shows 0.9 there.
        val layers = Layers({ _, _, _, _, _, _ -> })
        layers.set(7, IntBuffer.wrap(layerWords), 0, layerWords.size)
        layers.clock(0, 0)
        val easeIn = intArrayOf(1, 0.42f.toRawBits(), 0, 1f.toRawBits(), 1f.toRawBits())
        val track = intArrayOf(0, 0, 1, 1f.toRawBits(), 0, 1f.toRawBits(), 1f.toRawBits(), 0, 1, 0, 3, 0, 0, 0) +
            intArrayOf(1f.toRawBits(), 0.2f.toRawBits()) + easeIn + intArrayOf(1f.toRawBits(), 0.9f.toRawBits(), 0)
        layers.tracks(7, IntBuffer.wrap(track), 0, track.size)
        assertFalse(layers.sample(0L))
        assertEquals(0.9f, layers.node(7).alpha, 1e-3f)
    }

    @Test fun loweredColorTracksApplyWholeTrackEasing() {
        val seenBg = ArrayList<Int>()
        val layers = Layers({ _, words, _, _, _, _ -> seenBg.add(words[1]) })
        // Dash word -2 marks a colour-transition layer; background op 2's colour is word 1 of its drawing.
        val colorLayer = layerWords.copyOf().also { it[16] = -2 }
        layers.set(7, IntBuffer.wrap(colorLayer), 0, colorLayer.size)
        layers.clock(0, 0)

        // Encode colour channel tracks matching host/painted/src/lower.rs:color_tracks:
        // 9 evenly spaced samples (0..8) with linear per-segment easing (kind=1, 0,0,1,1) and the
        // transition's curve on the track itself.
        fun colorTrack(prop: Int, from: Float, to: Float, trackEasing: IntArray, startSec: Float = 0f): IntArray {
            val out = ArrayList<Int>()
            out.addAll(listOf(prop, startSec.toRawBits(), 0, 0, 0, 1f.toRawBits(), 1f.toRawBits(), 0, 2))
            for (w in trackEasing) out.add(w)
            out.add(9)
            for (i in 0..8) {
                val u = i / 8f
                out.add(u.toRawBits())
                out.add(Math.round(from + (to - from) * u).toFloat().toRawBits())
                out.addAll(listOf(1, 0f.toRawBits(), 0f.toRawBits(), 1f.toRawBits(), 1f.toRawBits()))
            }
            return out.toIntArray()
        }

        val steps2End = intArrayOf(2, 2, 1)
        val stepsWords =
            colorTrack(13, 220f, 5f, steps2End) +
            colorTrack(14, 38f, 150f, steps2End) +
            colorTrack(15, 38f, 105f, steps2End) +
            colorTrack(16, 255f, 255f, steps2End)
        layers.tracks(7, IntBuffer.wrap(stepsWords), 0, stepsWords.size)

        // At t = 250ms, steps(2, end) holds the initial colour (r=220, g=38, b=38).
        layers.sample(250_000_000L)
        assertEquals(0xffdc2626.toInt(), seenBg.last())

        // At t = 500ms, steps(2, end) jumps to 0.5 (midpoint r=113), and holds it at t = 750ms.
        layers.sample(500_000_000L)
        assertEquals(113, (seenBg.last() ushr 16) and 0xff)
        layers.sample(750_000_000L)
        assertEquals(113, (seenBg.last() ushr 16) and 0xff)

        // Steep ease-in cubic-bezier(0.95, 0.05, 0.795, 0.035): at t = 400ms progress is ~0.025, not 0.40.
        val steepEaseIn = intArrayOf(1, 0.95f.toRawBits(), 0.05f.toRawBits(), 0.795f.toRawBits(), 0.035f.toRawBits())
        val bezierWords =
            colorTrack(13, 0f, 255f, steepEaseIn) +
            colorTrack(14, 0f, 0f, steepEaseIn) +
            colorTrack(15, 0f, 0f, steepEaseIn) +
            colorTrack(16, 255f, 255f, steepEaseIn)
        layers.tracks(7, IntBuffer.wrap(bezierWords), 0, bezierWords.size)
        layers.sample(400_000_000L)
        val bezierRed = (seenBg.last() ushr 16) and 0xff
        assertTrue("expected steep ease-in red < 20 at t=0.4s, got $bezierRed", bezierRed < 20)

        // Overshooting easing (cubic-bezier or underdamped spring) extrapolates beyond 1.0 instead of clamping.
        val overshoot = intArrayOf(1, 0.34f.toRawBits(), 1.56f.toRawBits(), 0.64f.toRawBits(), 1f.toRawBits())
        val overshootWords =
            colorTrack(13, 50f, 150f, overshoot) +
            colorTrack(14, 50f, 50f, overshoot) +
            colorTrack(15, 50f, 50f, overshoot) +
            colorTrack(16, 255f, 255f, overshoot)
        layers.tracks(7, IntBuffer.wrap(overshootWords), 0, overshootWords.size)
        layers.sample(500_000_000L)
        val overshootRed = (seenBg.last() ushr 16) and 0xff
        assertTrue("expected overshoot red > 150 at t=0.5s, got $overshootRed", overshootRed > 150)

        // Delayed steps(2, jump-start) respects the CSS Easing before flag during delay (holds from at t = 250ms).
        val steps2Start = intArrayOf(2, 2, 0)
        val delayedWords =
            colorTrack(13, 0f, 255f, steps2Start, startSec = 0.5f) +
            colorTrack(14, 0f, 0f, steps2Start, startSec = 0.5f) +
            colorTrack(15, 0f, 0f, steps2Start, startSec = 0.5f) +
            colorTrack(16, 255f, 255f, steps2Start, startSec = 0.5f)
        layers.tracks(7, IntBuffer.wrap(delayedWords), 0, delayedWords.size)
        layers.sample(250_000_000L)
        assertEquals(0, (seenBg.last() ushr 16) and 0xff)
        layers.sample(500_000_000L)
        assertEquals(128, (seenBg.last() ushr 16) and 0xff)

        // Text colour tracks (props 9..12) also apply whole-track easing.
        val seenText = ArrayList<Int>()
        val textLayers = Layers({ _, words, _, _, _, _ -> seenText.add(words[3]) })
        val textLayerHeader = layerWords.copyOfRange(0, Layers.HEADER_WORDS).also { it[16] = -2 }
        val textDrawing = intArrayOf(9, 0, 14f.toRawBits(), 0xff000000.toInt(), 0, 0)
        val textLayer = textLayerHeader + textDrawing
        textLayers.set(8, IntBuffer.wrap(textLayer), 0, textLayer.size)
        textLayers.clock(0, 0)
        val textSteps =
            colorTrack(9, 200f, 20f, steps2End) +
            colorTrack(10, 0f, 0f, steps2End) +
            colorTrack(11, 0f, 0f, steps2End) +
            colorTrack(12, 255f, 255f, steps2End)
        textLayers.tracks(8, IntBuffer.wrap(textSteps), 0, textSteps.size)
        textLayers.sample(250_000_000L)
        assertEquals(200, (seenText.last() ushr 16) and 0xff)
        textLayers.sample(750_000_000L)
        assertEquals(110, (seenText.last() ushr 16) and 0xff)

        // Non-colour multi-keyframe tracks keep per-interval easing (3 stops with steps(2, end) on the track).
        val opacityLayers = Layers({ _, _, _, _, _, _ -> })
        opacityLayers.set(9, IntBuffer.wrap(layerWords), 0, layerWords.size)
        opacityLayers.clock(0, 0)
        val opacityTrack = intArrayOf(
            0, 0, 0, 0, 0, 1f.toRawBits(), 1f.toRawBits(), 0, 1,
            2, 2, 1, // steps(2, end) applied per keyframe interval
            3,
            0f.toRawBits(), 0f.toRawBits(), 0,
            0.5f.toRawBits(), 0.5f.toRawBits(), 0,
            1f.toRawBits(), 1f.toRawBits(), 0,
        )
        opacityLayers.tracks(9, IntBuffer.wrap(opacityTrack), 0, opacityTrack.size)
        // At t = 250ms, local progress in [0, 0.5] is 0.5 -> steps(2, end) = 0.5 -> opacity 0.25 (whole-track would give 0).
        opacityLayers.sample(250_000_000L)
        assertEquals(0.25f, opacityLayers.node(9).alpha, 1e-3f)
    }

    @Test fun layerBaseUpdatesTransformAndAlphaWithoutRerecording() {
        var recorded = 0
        val layers = Layers({ _, _, _, _, _, _ -> recorded++ })
        val header = intArrayOf(
            2f.toRawBits(), 0, 0, 2f.toRawBits(), 0, 0, // scale 2x
            0, 0, // pivot
            0, 0, 1f.toRawBits(), 0, 1f.toRawBits(), 0, 0, 1f.toRawBits(), // identity base
            -1, // no dash
        )
        layers.set(5, IntBuffer.wrap(header), 0, header.size)
        layers.sample(0L)
        assertEquals(0f, layers.node(5).translationX, 1e-3f)
        assertEquals(1f, layers.node(5).alpha, 1e-3f)

        val baseUpdate = intArrayOf(
            30f.toRawBits(), 0, 1f.toRawBits(), 0, 0.4f.toRawBits(), 0, 0, 1f.toRawBits()
        )
        layers.base(5, IntBuffer.wrap(baseUpdate), 0)
        assertTrue(layers.playing())
        assertFalse(layers.sample(16_000_000L))
        assertEquals(60f, layers.node(5).translationX, 1e-3f)
        assertEquals(0.4f, layers.node(5).alpha, 1e-3f)
        assertEquals(0, recorded)

        // Resetting back to 0 translation also updates the node in place.
        val zeroBase = intArrayOf(
            0, 0, 1f.toRawBits(), 0, 1f.toRawBits(), 0, 0, 1f.toRawBits()
        )
        layers.base(5, IntBuffer.wrap(zeroBase), 0)
        assertFalse(layers.sample(32_000_000L))
        assertEquals(0f, layers.node(5).translationX, 1e-3f)
        assertEquals(1f, layers.node(5).alpha, 1e-3f)
        assertEquals(0, recorded)
    }

    @Test fun layerBaseWithNegativeTranslationWalksThroughAllFourStreamWalkers() {
        val baseNeg = intArrayOf(
            34, 1, (-1f).toRawBits(), 0, 1f.toRawBits(), 0, 0.5f.toRawBits(), 0, 0, 1f.toRawBits()
        )
        // 1. Structure.end consumes 10 words even with negative tx bits.
        val replayOps = intArrayOf(29, 1) + baseNeg + intArrayOf(29, 2)
        val replayBuf = IntBuffer.wrap(replayOps)
        assertEquals(12, Structure().end(replayBuf, 2))

        // 2. Player.replay continues past op 34 and draws subsequent layer references.
        val visited = ArrayList<Int>()
        val n1 = RenderNode("l1").apply { setPosition(0, 0, 10, 10); beginRecording(); endRecording() }
        val n2 = RenderNode("l2").apply { setPosition(0, 0, 10, 10); beginRecording(); endRecording() }
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            layer = { id -> visited.add(id); if (id == 1) n1 else n2 }
        }
        val host = RenderNode("host").apply { setPosition(0, 0, 100, 100) }
        val c = host.beginRecording()
        player.replay(c, replayBuf, 0, replayOps.size)
        host.endRecording()
        assertEquals(listOf(1, 2), visited)

        // 3. Bounds.measure skips op 34 and bounds shapes that follow it.
        val fillAfterBase = baseNeg + intArrayOf(
            2, 0xff0000ff.toInt(), 10f.toRawBits(), 10f.toRawBits(), 20f.toRawBits(), 20f.toRawBits()
        ) + IntArray(8)
        val out = android.graphics.RectF()
        assertTrue(Bounds().measure(IntBuffer.wrap(fillAfterBase), 0, fillAfterBase.size, out))
        assertEquals(8f, out.left, 1e-3f)
        assertEquals(32f, out.right, 1e-3f)

        // An unclipped row (e.g. UNCLIPPED bit 30) must measure as unbounded so enclosing layers don't clip it.
        val unclippedRow = RenderNode("row").apply { setPosition(0, 0, 100, 116); setClipToBounds(false) }
        val rowBounds = Bounds().apply { row = { if (it == 5) unclippedRow else null } }
        assertFalse(rowBounds.measure(IntBuffer.wrap(intArrayOf(17, 5, 0, 0)), 0, 4, android.graphics.RectF()))

        // 4. ExactView.keepSlots walks past op 34 with negative tx and keeps later slot sets.
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).get()
        activity.intent.putExtra("async", "0")
        val view = ExactView(activity, false) {}
        val viewLayers = ExactView::class.java.getDeclaredField("layers").apply { isAccessible = true }.get(view) as Layers
        val viewSlots = ExactView::class.java.getDeclaredField("slots").apply { isAccessible = true }.get(view) as Slots
        viewLayers.set(1, IntBuffer.wrap(layerWords), 0, layerWords.size)
        val slotNode = viewSlots.node(9)
        val slotBody = intArrayOf(24, 9, background.size) + background
        val setsOps = baseNeg + slotBody
        val later = Structure.Later(IntBuffer.wrap(setsOps), 0, 0).apply { end = setsOps.size }
        view.keepSlots(later)
        viewLayers.sample(16_000_000L)
        assertEquals(-1f, viewLayers.node(1).translationX, 1e-3f)
        assertEquals(0.5f, viewLayers.node(1).alpha, 1e-3f)
        assertTrue(slotNode.hasDisplayList())
    }

    @Test fun deferredLayerSetSurvivesFreedRowAndReplacementLayerBase() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).get()
        activity.intent.putExtra("async", "0")
        val view = ExactView(activity, false) {}
        val viewLayers = ExactView::class.java.getDeclaredField("layers").apply { isAccessible = true }.get(view) as Layers
        val layerSetOp = intArrayOf(30, 7, layerWords.size) + layerWords
        val baseOp = intArrayOf(34, 7, 25f.toRawBits(), 0, 1f.toRawBits(), 0, 0.75f.toRawBits(), 0, 0, 1f.toRawBits())

        // A waiting row carrying LAYER_SET freed before being made must still record its layer.
        val freedRow = Structure.Later(IntBuffer.wrap(layerSetOp), 0, 0).apply {
            end = layerSetOp.size
            after.add(baseOp)
        }
        view.keepSlots(freedRow)
        viewLayers.sample(16_000_000L)
        val node = viewLayers.node(7)
        assertTrue("deferred LAYER_SET kept when waiting row is freed", node.hasDisplayList())
        assertEquals(25f, node.translationX, 1e-3f)
        assertEquals(0.75f, node.alpha, 1e-3f)
    }

    private fun scrollTrack(
        code: Int,
        scroller: Int,
        axis: Int,
        rangeA: Number,
        rangeB: Number,
        initialOffset: Float,
        from: Float,
        to: Float,
        delay: Float = 0f,
        duration: Float = 1f,
        iterations: Float = 1f,
        fill: Int = 3,
        direction: Int = 0,
        start: Float = 0f,
    ) = intArrayOf(
        code, start.toRawBits(), Layers.MODE_SCROLL, 0,
        delay.toRawBits(), duration.toRawBits(), iterations.toRawBits(), direction, fill,
        scroller, axis, *doubleWords(rangeA.toDouble()), *doubleWords(rangeB.toDouble()), initialOffset.toRawBits(),
        0, 2,
        0, from.toRawBits(), 0,
        1f.toRawBits(), to.toRawBits(), 0,
    )

    @Test fun scrollBoundTracksEvaluateAxesInitialOffsetAndZeroChoreographerSpin() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.set(8, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)

        // Vertical (axis = 0) opacity + translateX, with future start time that must never trigger startsAfter.
        val vertical = scrollTrack(0, scroller = 10, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 50f,
            from = 0f, to = 1f, start = 999f) +
            scrollTrack(1, scroller = 10, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 50f,
                from = 0f, to = 100f, start = 999f)
        // Horizontal (axis = 1) opacity on scroller 11.
        val horizontal = scrollTrack(0, scroller = 11, axis = 1, rangeA = 0f, rangeB = 200f, initialOffset = 40f,
            from = 0f, to = 1f)
        layers.tracks(7, IntBuffer.wrap(vertical), 0, vertical.size)
        layers.tracks(8, IntBuffer.wrap(horizontal), 0, horizontal.size)
        assertTrue(layers.hasScrollTracks())
        assertFalse("scroll tracks never report startsAfter", layers.startsAfter(0L))

        // First sample applies initialOffset and settles immediately with zero frame loop.
        assertFalse(layers.sample(0L))
        assertFalse(layers.playing())
        assertFalse(layers.startsAfter(0L))
        assertEquals(0.25f, layers.node(7).alpha, 1e-4f)
        assertEquals(25f, layers.node(7).translationX, 1e-3f)
        assertEquals(0.2f, layers.node(8).alpha, 1e-4f)

        // Vertical scroll updates axis=0 layer (ignoring X) without marking playing.
        assertTrue(layers.scroll(10, 999f, 100f, 16_000_000L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-4f)
        assertEquals(50f, layers.node(7).translationX, 1e-3f)
        assertFalse(layers.playing())
        assertFalse(layers.sample(32_000_000L))
        assertFalse(layers.startsAfter(32_000_000L))
        assertFalse("unchanged offset is a no-op", layers.scroll(10, 999f, 100f, 48_000_000L))

        // Horizontal scroll updates axis=1 layer (ignoring Y).
        assertTrue(layers.scroll(11, 150f, 999f, 48_000_000L))
        assertEquals(0.75f, layers.node(8).alpha, 1e-4f)
        assertFalse(layers.playing())
    }

    @Test fun scrollBoundTracksMatchTimelineRangeEdgeCases() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer(alpha = 0.8f)
        for (id in 1..4) layers.set(id, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)

        // 1. Negative / view() range [-200, 600] with fill: none (returns base 0.8 outside range).
        val viewTrack = scrollTrack(0, scroller = 10, axis = 0, rangeA = -200f, rangeB = 600f, initialOffset = 0f,
            from = 0f, to = 1f, fill = 0)
        // 2. Zero-length step range [100, 100] with fill: both and fill: none.
        val stepBoth = scrollTrack(0, scroller = 11, axis = 0, rangeA = 100f, rangeB = 100f, initialOffset = 0f,
            from = 0.2f, to = 0.9f, fill = 3)
        // 3. Delay > 0 (delay 0.25, duration 0.75 -> end 1.0) with fill: none.
        val delayed = scrollTrack(0, scroller = 12, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 0f,
            from = 0f, to = 1f, delay = 0.25f, duration = 0.75f, fill = 0)
        // 4. Infinite iterations hold start (max(delay, 0)).
        val endless = scrollTrack(0, scroller = 13, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 0f,
            from = 0.3f, to = 0.9f, iterations = Float.POSITIVE_INFINITY, fill = 3)

        layers.tracks(1, IntBuffer.wrap(viewTrack), 0, viewTrack.size)
        layers.tracks(2, IntBuffer.wrap(stepBoth), 0, stepBoth.size)
        layers.tracks(3, IntBuffer.wrap(delayed), 0, delayed.size)
        layers.tracks(4, IntBuffer.wrap(endless), 0, endless.size)
        assertFalse(layers.sample(0L))
        assertFalse(layers.playing())

        // Negative / view() range: at 0 -> (0 - (-200)) / 800 = 0.25; overscroll returns base 0.8.
        assertEquals(0.25f, layers.node(1).alpha, 1e-4f)
        layers.scroll(10, 0f, -200f, 0L)
        assertEquals(0f, layers.node(1).alpha, 1e-4f)
        layers.scroll(10, 0f, -250f, 0L)
        assertEquals("before negative range with fill:none returns base", 0.8f, layers.node(1).alpha, 1e-4f)
        layers.scroll(10, 0f, 600f, 0L)
        assertEquals("at end of range with fill:none returns base", 0.8f, layers.node(1).alpha, 1e-4f)
        layers.scroll(10, 0f, 200f, 0L)
        assertEquals(0.5f, layers.node(1).alpha, 1e-4f)

        // Zero-length step: < 100 -> before (0.2), >= 100 -> after (0.9).
        assertEquals(0.2f, layers.node(2).alpha, 1e-4f)
        layers.scroll(11, 0f, 99.9f, 0L)
        assertEquals(0.2f, layers.node(2).alpha, 1e-4f)
        layers.scroll(11, 0f, 100f, 0L)
        assertEquals(0.9f, layers.node(2).alpha, 1e-4f)
        layers.scroll(11, 0f, 200f, 0L)
        assertEquals(0.9f, layers.node(2).alpha, 1e-4f)
        val stepNone = scrollTrack(0, scroller = 11, axis = 0, rangeA = 100f, rangeB = 100f, initialOffset = 100f,
            from = 0.2f, to = 0.9f, fill = 0)
        layers.tracks(2, IntBuffer.wrap(stepNone), 0, stepNone.size)
        layers.sample(0L)
        assertEquals("zero-length step with fill:none returns base", 0.8f, layers.node(2).alpha, 1e-4f)

        // Delay > 0: before 25% returns base (0.8), 25% starts active (0), 62.5% is midpoint (0.5), 100% returns base.
        assertEquals(0.8f, layers.node(3).alpha, 1e-4f)
        layers.scroll(12, 0f, 10f, 0L)
        assertEquals(0.8f, layers.node(3).alpha, 1e-4f)
        layers.scroll(12, 0f, 25f, 0L)
        assertEquals(0f, layers.node(3).alpha, 1e-4f)
        layers.scroll(12, 0f, 62.5f, 0L)
        assertEquals(0.5f, layers.node(3).alpha, 1e-4f)
        layers.scroll(12, 0f, 100f, 0L)
        assertEquals(0.8f, layers.node(3).alpha, 1e-4f)

        // Infinite iterations stay at start value across scroll offsets and never spin.
        assertEquals(0.3f, layers.node(4).alpha, 1e-4f)
        layers.scroll(13, 0f, 50f, 0L)
        assertEquals(0.3f, layers.node(4).alpha, 1e-4f)
        layers.scroll(13, 0f, 500f, 0L)
        assertEquals(0.3f, layers.node(4).alpha, 1e-4f)
        assertFalse(layers.playing())
    }

    @Test fun mixedClockAndScrollTracksShareOneLayerWithoutSpinningAfterClockEnds() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val mixed = simpleTrack(0, 0f, 1f, fill = 3) +
            scrollTrack(1, scroller = 10, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 0f, from = 0f, to = 200f)
        layers.tracks(7, IntBuffer.wrap(mixed), 0, mixed.size)

        // While clock track is live, sample() keeps playing() true.
        assertTrue(layers.sample(250_000_000L))
        assertTrue(layers.playing())
        assertEquals(0.25f, layers.node(7).alpha, 1e-3f)
        assertEquals(0f, layers.node(7).translationX, 1e-3f)

        // Scroll mid-clock updates both the scroll property and the clock property at the given timestamp.
        assertTrue(layers.scroll(10, 0f, 50f, 500_000_000L))
        assertTrue(layers.playing())
        assertEquals(0.5f, layers.node(7).alpha, 1e-3f)
        assertEquals(100f, layers.node(7).translationX, 1e-3f)

        // Once the clock track ends, playing() becomes false while keeping the live scroll offset.
        assertFalse(layers.sample(1_000_000_000L))
        assertFalse(layers.playing())
        assertEquals(1f, layers.node(7).alpha, 1e-3f)
        assertEquals(100f, layers.node(7).translationX, 1e-3f)

        // Subsequent scrolls keep updating the layer with zero frame loop.
        assertTrue(layers.scroll(10, 0f, 75f, 2_000_000_000L))
        assertFalse(layers.playing())
        assertEquals(1f, layers.node(7).alpha, 1e-3f)
        assertEquals(150f, layers.node(7).translationX, 1e-3f)
    }

    @Test fun scrollBoundDashSkipsOffscreenRowsAndGroupShiftAndCleanupWork() {
        val seenDash = ArrayList<Float>()
        val layers = Layers({ _, words, _, _, _, _ -> seenDash.add(Float.fromBits(words[2])) })
        var visible = false
        layers.rowShows = Layers.RowShows { visible }

        // Scroll-bound dash in row 5 skips re-recording while offscreen, then records once visible.
        val dashDrawing = background.copyOf().also { it[2] = 0f.toRawBits() }
        val dashWords = identityLayer(dashWord = 2, drawing = dashDrawing)
        layers.set(9, IntBuffer.wrap(dashWords), 0, dashWords.size)
        layers.inRow(9, 5)
        val dashTrack = scrollTrack(6, scroller = 10, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 0f,
            from = 0f, to = 40f)
        layers.tracks(9, IntBuffer.wrap(dashTrack), 0, dashTrack.size)
        layers.sample(0L)
        assertTrue(seenDash.isEmpty())
        layers.scroll(10, 0f, 50f, 0L)
        assertTrue("offscreen row skips dash re-recording", seenDash.isEmpty())
        assertFalse(layers.playing())
        // Its row comes into view with the scroller at rest (another scroller moved it): the phase it skipped records.
        visible = true
        assertTrue(layers.scroll(10, 0f, 50f, 0L))
        assertEquals(listOf(20f), seenDash)
        assertFalse(layers.scroll(10, 0f, 50f, 0L))
        visible = false
        layers.scroll(10, 0f, 75f, 0L)
        visible = true
        assertTrue(layers.scroll(10, 0f, 75f, 0L))
        assertEquals(listOf(20f, 30f), seenDash)
        assertFalse(layers.playing())

        // Where its group shows it, then where Scrolling has it, then its group again once Scrolling lets it go.
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        val alphaTrack = scrollTrack(0, scroller = 20, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 10f,
            from = 0f, to = 1f)
        layers.tracks(7, IntBuffer.wrap(alphaTrack), 0, alphaTrack.size)
        layers.sample(0L)
        assertEquals(0.1f, layers.node(7).alpha, 1e-4f)
        val at = TestSource().apply { live[10] = 75f }
        // -80 px at scale 2 = +40 pts -> 10 + 40 = 50 pts (0.5).
        at.shown[20] = -80f
        assertTrue(layers.sampleScrolls(2f, at.source, 0L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-4f)
        at.live[20] = 80f
        assertTrue(layers.sampleScrolls(2f, at.source, 0L))
        assertEquals(0.8f, layers.node(7).alpha, 1e-4f)
        at.shown[20] = -40f
        assertFalse("the group does not move a scroller Scrolling has", layers.sampleScrolls(2f, at.source, 0L))
        at.live.remove(20); at.shown[20] = -80f
        assertTrue(layers.sampleScrolls(2f, at.source, 0L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-4f)
        // A paint that sends the same track again draws the scroller at 10.
        layers.repainted(null)
        layers.tracks(7, IntBuffer.wrap(alphaTrack), 0, alphaTrack.size)
        at.shown[20] = 0f
        layers.sampleScrolls(2f, at.source, 0L)
        assertEquals(0.1f, layers.node(7).alpha, 1e-4f)
        // Replacing tracks with another scroller unlinks old scroller 20.
        val movedTrack = scrollTrack(0, scroller = 21, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 0f,
            from = 0f, to = 1f)
        layers.tracks(7, IntBuffer.wrap(movedTrack), 0, movedTrack.size)
        assertFalse(layers.scroll(20, 0f, 90f, 0L))
        assertTrue(layers.scroll(21, 0f, 60f, 0L))
        assertEquals(0.6f, layers.node(7).alpha, 1e-4f)
        // Freeing & flushing both scroll-bound layers cleans up scrollLayers completely.
        layers.free(7); layers.free(9)
        layers.flush {}
        assertFalse(layers.hasScrollTracks())
        assertFalse(layers.scroll(21, 0f, 100f, 0L))
        assertFalse(layers.playing())

        // Invalid wire encodings fail loudly.
        val badMode = alphaTrack.copyOf().also { it[2] = 3 }
        val badAxis = alphaTrack.copyOf().also { it[10] = 2 }
        val badRange = scrollTrack(0, scroller = 20, axis = 0, rangeA = 50f, rangeB = 10f, initialOffset = 0f,
            from = 0f, to = 1f)
        layers.set(10, IntBuffer.wrap(words), 0, words.size)
        assertThrows(IllegalArgumentException::class.java) { layers.tracks(10, IntBuffer.wrap(badMode), 0, badMode.size) }
        assertThrows(IllegalArgumentException::class.java) { layers.tracks(10, IntBuffer.wrap(badAxis), 0, badAxis.size) }
        assertThrows(IllegalArgumentException::class.java) { layers.tracks(10, IntBuffer.wrap(badRange), 0, badRange.size) }
    }

    /** Where a test's scrollers are, as [Layers.ScrollSource] says, down: [live], in points, where Scrolling has one
     * ([stream]: where the last stream had it, else the same; [drawn]: where the last paint drew it, in device pixels);
     * else its group's translation in the last stream, in device pixels ([shown]), and the reader's own scrolls of it
     * since, in points ([own]). */
    private class TestSource {
        val live = HashMap<Int, Float>()
        val stream = HashMap<Int, Float>()
        val drawn = HashMap<Int, Float>()
        val shown = HashMap<Int, Float>()
        val own = HashMap<Int, Float>()
        val source = Layers.ScrollSource { id, at ->
            val y = live[id]
            if (y == null) { at.group(0f, shown[id] ?: 0f, 0f, own[id] ?: 0f); return@ScrollSource }
            at.live = true; at.shown[0] = y; at.own[0] = stream[id] ?: y; at.drawn[0] = drawn[id] ?: Float.NaN
            at.shown[1] = 0f; at.own[1] = 0f; at.drawn[1] = Float.NaN
        }
    }

    /** A move (op 22) of [scroller] by [ty] device pixels down. */
    private fun moveOf(scroller: Int, ty: Float) = IntBuffer.wrap(intArrayOf(22, 1, scroller, 0, ty.toRawBits()))

    @Test fun aScrollRangeNarrowerThanAFloatsStepKeepsItsSlope() {
        // `animation-range: entry 49.999% entry 50.001%` for a subject entering from 1000 to 1001 points, as
        // motion's `Offset::along` places it: both ends are 1000.5 as floats, which would make the range a step there.
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        fun entry(percent: Float) = 1000.0 + (1001.0 - 1000.0) * percent.toDouble() / 100.0
        assertEquals(entry(49.999f).toFloat(), entry(50.001f).toFloat(), 0f)
        val track = scrollTrack(0, scroller = 10, axis = 0, rangeA = entry(49.999f), rangeB = entry(50.001f),
            initialOffset = 1000.5f, from = 0f, to = 1f)
        layers.tracks(7, IntBuffer.wrap(track), 0, track.size)
        layers.sample(0L)
        assertEquals(0.5f, layers.node(7).alpha, 1e-3f)
    }

    @Test fun rustScrollBoundTracksSampleAsTheEngine() {
        // exact2's tracks for a bar `progress 1s ease-in-out 0.5s both` fades from 0.2 to 1 over its scroller's offsets
        // 100 to 300 points down, sent with a stream that has the scroller at 150. lower_timeline_tests.rs writes them
        // and checks the engine gives these opacities at these offsets.
        val bytes = javaClass.getResourceAsStream("/scroll-bound-tracks.ops")!!.use { it.readBytes() }
        val buffer = java.nio.ByteBuffer.wrap(bytes).order(java.nio.ByteOrder.LITTLE_ENDIAN).asIntBuffer()
        val tracks = IntArray(buffer.remaining()).also { buffer.get(it) }
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        layers.tracks(7, IntBuffer.wrap(tracks), 0, tracks.size)
        assertFalse(layers.sample(0L))
        assertEquals("where the stream has the scroller", 0.2f, layers.node(7).alpha, 1e-3f)
        val scroller = tracks[9]
        for ((at, opacity) in SCROLL_BOUND_SAMPLES) {
            layers.scroll(scroller, 0f, at, 0L)
            assertEquals("at $at", opacity, layers.node(7).alpha, 1e-3f)
        }
        assertFalse(layers.playing())
    }

    @Test fun aMoveLeavesAScrollerItDoesNotMoveUnsampled() {
        // A move names every group the last paint drew. Scroller 11, where it was, has nothing to sample again.
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        for (id in 7..8) layers.set(id, IntBuffer.wrap(words), 0, words.size)
        val at = TestSource()
        for ((layer, scroller) in listOf(7 to 10, 8 to 11)) {
            val t = scrollTrack(0, scroller = scroller, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f,
                from = 0f, to = 1f)
            layers.tracks(layer, IntBuffer.wrap(t), 0, t.size)
        }
        layers.sampleScrolls(2f, at.source, 0L)
        val move = IntBuffer.wrap(intArrayOf(22, 2, 10, 0, (-200f).toRawBits(), 11, 0, 0))
        layers.moved(move, 2f, intArrayOf(10, 0, 100f.toRawBits(), 11, 0, 0))
        val scrollers = Layers::class.java.getDeclaredField("scrollers").apply { isAccessible = true }
            .get(layers) as android.util.SparseArray<*>
        val unmoved = scrollers.get(11)!!
        assertFalse(unmoved.javaClass.getDeclaredField("stale").apply { isAccessible = true }.getBoolean(unmoved))
        at.shown[10] = -200f
        assertTrue(layers.sampleScrolls(2f, at.source, 0L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-4f)
        assertEquals(0f, layers.node(8).alpha, 1e-4f)
    }

    @Test fun aScrollOfOneScrollerLeavesAnothersClockToTheFrameLoop() {
        // Layer 8 follows scroller 11 and plays an endless clock fade. A scroll of scroller 10 samples 10's layers: 8's
        // fade advances at its display callback, not at the scroll's input time.
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        for (id in 7..8) layers.set(id, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val a = scrollTrack(0, scroller = 10, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 1f)
        val b = scrollTrack(1, scroller = 11, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 100f) +
            simpleTrack(0, 0f, 1f, iterations = Float.POSITIVE_INFINITY)
        layers.tracks(7, IntBuffer.wrap(a), 0, a.size)
        layers.tracks(8, IntBuffer.wrap(b), 0, b.size)
        val at = TestSource()
        assertTrue(layers.sampleScrolls(2f, at.source, 250_000_000L))
        assertEquals(0.25f, layers.node(8).alpha, 1e-4f)
        at.shown[10] = -200f
        assertTrue(layers.sampleScrolls(2f, at.source, 500_000_000L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-4f)
        assertEquals(0.25f, layers.node(8).alpha, 1e-4f)
        assertTrue(layers.playing())
        assertTrue(layers.sample(500_000_000L))
        assertEquals(0.5f, layers.node(8).alpha, 1e-4f)
    }

    @Test fun aLayerUnboundTwiceThenFreedIsSampledNoMore() {
        // Before a scroll sample, op 31 takes the layer's scroll track, gives it back and takes it again, and op 32 frees
        // the layer: the next sample leaves the freed layer's node alone.
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val track = scrollTrack(0, scroller = 10, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 100f,
            from = 0f, to = 1f)
        fun take(t: IntArray) = layers.tracks(7, IntBuffer.wrap(t), 0, t.size)
        val at = TestSource()
        take(track)
        assertTrue(layers.sampleScrolls(2f, at.source, 0L))
        val node = layers.node(7)
        assertEquals(0.5f, node.alpha, 1e-4f)
        take(IntArray(0))
        take(track)
        take(IntArray(0))
        layers.free(7)
        layers.flush { }
        assertFalse(layers.sampleScrolls(2f, at.source, 0L))
        assertEquals(0.5f, node.alpha, 1e-4f)
    }

    @Test fun aScrollerIsWhereItsStreamsSaidItIsAndItsGroupMovedItSince() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        for (id in 7..20) layers.set(id, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val at = TestSource()
        fun track(scroller: Int, initialOffset: Float, step: Boolean = false) = scrollTrack(0, scroller = scroller, axis = 0,
            rangeA = if (step) 100f else 0f, rangeB = if (step) 100f else 200f, initialOffset = initialOffset, from = 0f, to = 1f)
        fun take(id: Int, t: IntArray, replayed: Boolean = false) = layers.tracks(id, IntBuffer.wrap(t), 0, t.size, replayed)
        fun sample() = layers.sampleScrolls(2f, at.source, 0L)
        fun alpha(id: Int) = layers.node(id).alpha
        // A paint draws every group untranslated, each scroller's rows where [painted] says ([Native.painted]).
        fun repaint(painted: IntArray? = null) { layers.repainted(painted); at.shown.clear() }
        fun paintedAt(scroller: Int, y: Float) = intArrayOf(scroller, 0f.toRawBits(), y.toRawBits())

        // Painted at 0, then its group moved 200 px at 2x: 100 points. Scrolling has it at 110, 100 in the last stream;
        // a driver takes it over with the finger's 20 px no stream has yet: 110 still, not where the group is.
        take(7, track(1, 0f))
        at.shown[1] = -200f
        assertTrue(sample())
        assertEquals(0.5f, alpha(7), 1e-4f)
        at.live[1] = 110f; at.stream[1] = 100f; at.drawn[1] = 0f
        assertTrue(sample())
        assertEquals(0.55f, alpha(7), 1e-4f)
        at.live.remove(1); at.own[1] = 10f
        assertFalse(sample())
        assertEquals(0.55f, alpha(7), 1e-4f)

        // Moved to 100, then painted there with a new layer's track encoded at 100, then painted again with no track: a
        // paint says where it drew the scroller, as exact2 sends a kept layer's track again only when it changes. Both
        // layers stay at 100, and go on together.
        take(8, track(2, 0f))
        at.shown[2] = -200f
        sample()
        repaint(paintedAt(2, 100f))
        take(9, track(2, 100f))
        sample()
        assertEquals(0.5f, alpha(8), 1e-4f)
        repaint(paintedAt(2, 100f))
        assertFalse(sample())
        assertEquals(0.5f, alpha(8), 1e-4f)
        assertEquals(0.5f, alpha(9), 1e-4f)
        at.shown[2] = -100f
        assertTrue(sample())
        assertEquals(0.75f, alpha(8), 1e-4f)
        assertEquals(0.75f, alpha(9), 1e-4f)

        // Painted at 99.875, short of a zero-length range at 100. A move that rounds to the same pixel brings a track
        // encoded at 100: every track that follows the scroller is there, past the step.
        take(10, track(3, 99.875f, step = true))
        sample()
        assertEquals(0f, alpha(10), 1e-4f)
        layers.inMove(moveOf(3, 0f), 2f) { take(11, track(3, 100f, step = true)) }
        assertTrue(sample())
        assertEquals(1f, alpha(10), 1e-4f)
        assertEquals(1f, alpha(11), 1e-4f)

        // The reader's own quarter pixel takes it there too, and the move that takes that scroll, translating the group
        // no whole pixel, leaves it there. A move the painter's rounding of that offset does not give places it anew.
        take(12, track(4, 99.875f, step = true))
        at.own[4] = 0.125f
        sample()
        assertEquals(1f, alpha(12), 1e-4f)
        layers.scrolled(4, 0f, 0.25f, 2f)
        at.own[4] = 0f
        assertFalse(sample())
        assertEquals(1f, alpha(12), 1e-4f)
        at.shown[4] = 2f
        assertTrue(sample())
        assertEquals(0f, alpha(12), 1e-4f)

        // A move brings a track encoded at 100 for the first of scroller 5's layers. The next paint frees that layer and
        // carries no track: it drew the scroller where the move put it.
        take(13, track(5, 0f)); take(14, track(5, 0f))
        layers.inMove(moveOf(5, -200f), 2f) { take(13, track(5, 100f)) }
        at.shown[5] = -200f
        sample()
        assertEquals(0.5f, alpha(14), 1e-4f)
        repaint(paintedAt(5, 100f))
        layers.free(13)
        assertFalse(sample())
        assertEquals(0.5f, alpha(14), 1e-4f)

        // A paint that moved scroller 10 from 0 to 90 points carries no track of it: it says where it drew the rows.
        take(20, track(10, 0f))
        sample()
        assertEquals(0f, alpha(20), 1e-4f)
        repaint(paintedAt(10, 90f))
        assertTrue(sample())
        assertEquals(0.45f, alpha(20), 1e-4f)

        // A row waits from a paint that drew scroller 6 at 0. The next paint draws it at 100, and a move takes it 100 px
        // on at 2x before the row is made: its layer shows where the move put the scroller, not where its track says.
        repaint(paintedAt(6, 100f))
        at.shown[6] = -100f
        take(15, track(6, 0f), replayed = true)
        sample()
        assertEquals(0.75f, alpha(15), 1e-4f)
        // Of a scroller whose rows no paint drew, a row made later is where its track says.
        take(17, track(8, 100f), replayed = true)
        sample()
        assertEquals(0.5f, alpha(17), 1e-4f)
        assertFalse(layers.playing())

        // A move that does not place a track's scroller cannot carry it, whether or not the reader knows the scroller.
        assertThrows(IllegalArgumentException::class.java) { layers.inMove(moveOf(3, 0f), 2f) { take(18, track(9, 0f)) } }
        assertThrows(IllegalArgumentException::class.java) { layers.inMove(moveOf(3, 0f), 2f) { take(19, track(2, 0f)) } }
    }

    @Test fun followingAScrollAllocatesNothing() {
        // Looking each layer's scroller up by a boxed id (every id over 127) was 1.6 KB a scroll for 100 layers.
        val layers = Layers({ _, _, _, _, _, _ -> })
        layers.clock(0, 0)
        val words = identityLayer()
        val track = scrollTrack(0, scroller = 200, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f,
            from = 0f, to = 1f)
        for (id in 100 until 200) {
            layers.set(id, IntBuffer.wrap(words), 0, words.size)
            layers.tracks(id, IntBuffer.wrap(track), 0, track.size)
        }
        layers.sample(0L)
        var y = 0f
        val source = Layers.ScrollSource { _, at ->
            at.live = true; at.shown[0] = y; at.own[0] = y; at.drawn[0] = Float.NaN
            at.shown[1] = 0f; at.own[1] = 0f; at.drawn[1] = Float.NaN
        }
        // Past the interpreter's first runs, which allocate for themselves.
        for (k in 0 until 2000) {
            y = (k % 200).toFloat()
            layers.sampleScrolls(2f, source, 0L)
            layers.scroll(200, 0f, y + 1f, 0L)
        }
        val bean = java.lang.management.ManagementFactory.getThreadMXBean() as com.sun.management.ThreadMXBean
        assertTrue(bean.isThreadAllocatedMemorySupported)
        bean.isThreadAllocatedMemoryEnabled = true
        y = 120f
        val before = bean.currentThreadAllocatedBytes
        assertTrue(layers.sampleScrolls(2f, source, 0L))
        assertTrue(layers.scroll(200, 0f, 160f, 0L))
        assertEquals(0L, bean.currentThreadAllocatedBytes - before)
        assertEquals(0.8f, layers.node(150).alpha, 1e-4f)
    }

    @Test fun aScrollerNoLayerFollowsAnyMoreCostsAScrollNothing() {
        // Layer 7 follows scroller 20 until an empty op 31 takes its only track: the reader lets the scroller go at
        // once, though a paint draws its rows and a move moves them, and the scroll path asks nothing of it.
        val layers = Layers({ _, _, _, _, _, _ -> })
        layers.clock(0, 0)
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        val track = scrollTrack(0, scroller = 20, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 1f)
        layers.tracks(7, IntBuffer.wrap(track), 0, track.size)
        var asked = 0
        val source = Layers.ScrollSource { _, at -> asked++; at.group(0f, 0f, 0f, 0f) }
        layers.sampleScrolls(2f, source, 0L)
        assertEquals(1, asked)
        val scrollers = Layers::class.java.getDeclaredField("scrollers").apply { isAccessible = true }
        fun followed() = (scrollers.get(layers) as android.util.SparseArray<*>).size()
        assertEquals(1, followed())
        layers.tracks(7, IntBuffer.wrap(IntArray(0)), 0, 0)
        assertEquals(0, followed())
        assertFalse(layers.hasScrollTracks())
        layers.repainted(intArrayOf(20, 0, 0))
        layers.moved(IntBuffer.wrap(intArrayOf(22, 1, 20, 0, (-20f).toRawBits())), 2f)
        layers.scrolled(20, 0f, 4f, 2f)
        layers.sampleScrolls(2f, source, 0L)
        assertEquals(1, asked)
        assertEquals(0, followed())
        // Followed again, it is asked again.
        layers.tracks(7, IntBuffer.wrap(track), 0, track.size)
        assertTrue(layers.hasScrollTracks())
        layers.sampleScrolls(2f, source, 0L)
        assertEquals(2, asked)
    }

    @Test fun movedAndStatedScrollerPreserveOffsetsAcrossRepaintAndTwoAxes() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer()
        layers.set(7, IntBuffer.wrap(words), 0, words.size)
        layers.set(8, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)
        val tY = scrollTrack(0, scroller = 1, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 1f)
        val tX = scrollTrack(0, scroller = 1, axis = 1, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 1f)
        layers.tracks(7, IntBuffer.wrap(tY), 0, tY.size)
        layers.tracks(8, IntBuffer.wrap(tX), 0, tX.size)
        // SHIFT folded before a paint rebases both axes cleanly when the paint omits unchanged tracks.
        layers.moved(IntBuffer.wrap(intArrayOf(22, 1, 1, (-100f).toRawBits(), (-200f).toRawBits())), 2f)
        layers.repainted(null)
        val source = Layers.ScrollSource { _, at -> at.group(0f, 0f, 0f, 0f) }
        assertTrue(layers.sampleScrolls(2f, source, 0L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-4f)
        assertEquals(0.25f, layers.node(8).alpha, 1e-4f)
        // statedScroller + scrolled carry both axes accurately even when the group stays untranslated.
        layers.statedScroller(1, 80f, 120f, 160f, 240f, 2f)
        layers.scrolled(1, 40f, 20f, 2f)
        layers.repainted(null)
        val pendingSource = Layers.ScrollSource { _, at -> at.group(0f, 0f, 20f, 10f) }
        assertTrue(layers.sampleScrolls(2f, pendingSource, 0L))
        assertEquals(0.7f, layers.node(7).alpha, 1e-4f)
        assertEquals(0.6f, layers.node(8).alpha, 1e-4f)
        assertFalse(layers.playing())
    }

    @Test fun clockTicksReuseCachedScrollTrackSamplesInCompositeOrder() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val words = identityLayer(alpha = 0.9f)
        for (id in 7..9) layers.set(id, IntBuffer.wrap(words), 0, words.size)
        layers.clock(0, 0)

        // Layer 7: clock-driven opacity + scroll-driven translateX on scroller 10.
        val mixed = simpleTrack(0, 0f, 1f, fill = 3) +
            scrollTrack(1, scroller = 10, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 25f, from = 0f, to = 200f)
        layers.tracks(7, IntBuffer.wrap(mixed), 0, mixed.size)
        val afterBind = layers.scrollSamples
        assertEquals(1, afterBind)

        // Repeated clock ticks advance opacity without re-sampling the stationary scroll track.
        assertTrue(layers.sample(100_000_000L))
        assertEquals(0.1f, layers.node(7).alpha, 1e-3f)
        assertEquals(50f, layers.node(7).translationX, 1e-3f)
        assertEquals(afterBind, layers.scrollSamples)
        assertTrue(layers.sample(250_000_000L))
        assertEquals(0.25f, layers.node(7).alpha, 1e-3f)
        assertEquals(50f, layers.node(7).translationX, 1e-3f)
        assertEquals(afterBind, layers.scrollSamples)
        assertTrue(layers.sample(500_000_000L))
        assertEquals(0.5f, layers.node(7).alpha, 1e-3f)
        assertEquals(50f, layers.node(7).translationX, 1e-3f)
        assertEquals(afterBind, layers.scrollSamples)

        // Moving scroller 10 re-samples once, then subsequent clock ticks reuse the new cached value.
        assertTrue(layers.scroll(10, 0f, 50f, 600_000_000L))
        assertEquals(afterBind + 1, layers.scrollSamples)
        assertEquals(100f, layers.node(7).translationX, 1e-3f)
        assertTrue(layers.sample(750_000_000L))
        assertEquals(0.75f, layers.node(7).alpha, 1e-3f)
        assertEquals(100f, layers.node(7).translationX, 1e-3f)
        assertEquals(afterBind + 1, layers.scrollSamples)
        assertFalse(layers.scroll(10, 0f, 50f, 750_000_000L))
        assertEquals(afterBind + 1, layers.scrollSamples)

        // Re-binding op 31 with a new range at the same offset re-samples once and caches again.
        val rebound = simpleTrack(0, 0f, 1f, fill = 3) +
            scrollTrack(1, scroller = 10, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 50f, from = 0f, to = 200f)
        layers.tracks(7, IntBuffer.wrap(rebound), 0, rebound.size)
        assertEquals(afterBind + 2, layers.scrollSamples)
        assertTrue(layers.sample(800_000_000L))
        assertEquals(0.8f, layers.node(7).alpha, 1e-3f)
        assertEquals(50f, layers.node(7).translationX, 1e-3f)
        assertEquals(afterBind + 2, layers.scrollSamples)

        // CSS composite order on a shared property (opacity), both orders, including out-of-effect NaN cache entries:
        // Layer 8: scroll opacity (0.4 cached) BEFORE clock opacity (fill: none, active 0..1s).
        val scrollThenClock = scrollTrack(0, scroller = 11, axis = 0, rangeA = 0f, rangeB = 100f, initialOffset = 40f,
            from = 0f, to = 1f, fill = 3) + simpleTrack(0, 0.2f, 0.8f, fill = 0)
        // Layer 9: clock opacity BEFORE scroll opacity (fill: none, range 50..100 -> NaN at offset 20, 0.5 at offset 75).
        val clockThenScroll = simpleTrack(0, 0.2f, 0.8f, fill = 3) +
            scrollTrack(0, scroller = 12, axis = 0, rangeA = 50f, rangeB = 100f, initialOffset = 20f,
                from = 0f, to = 1f, fill = 0)
        layers.tracks(8, IntBuffer.wrap(scrollThenClock), 0, scrollThenClock.size)
        layers.tracks(9, IntBuffer.wrap(clockThenScroll), 0, clockThenScroll.size)
        val afterCompositeBind = layers.scrollSamples
        assertEquals(afterBind + 4, afterCompositeBind)

        // Mid-clock (0.5s): layer 8 clock overrides cached scroll (0.5); layer 9 cached NaN scroll lets clock show (0.5).
        assertTrue(layers.sample(500_000_000L))
        assertEquals(0.5f, layers.node(8).alpha, 1e-3f)
        assertEquals(0.5f, layers.node(9).alpha, 1e-3f)
        assertEquals(afterCompositeBind, layers.scrollSamples)

        // Past clock end (1.5s): layer 8 clock is out of effect (fill:none) so cached scroll (0.4) wins; layer 9 clock
        // holds 0.8 while cached scroll is still NaN.
        assertFalse(layers.sample(1_500_000_000L))
        assertEquals(0.4f, layers.node(8).alpha, 1e-3f)
        assertEquals(0.8f, layers.node(9).alpha, 1e-3f)
        assertEquals(afterCompositeBind, layers.scrollSamples)

        // Scrolling scroller 12 into range (75 -> 0.5) re-samples layer 9's scroll track once and overrides the clock.
        assertTrue(layers.scroll(12, 0f, 75f, 1_500_000_000L))
        assertEquals(afterCompositeBind + 1, layers.scrollSamples)
        assertEquals(0.5f, layers.node(9).alpha, 1e-3f)
    }

    @Test fun scrollBoundTransformTracksMoveScaleAndRotateWithoutRepaintingOrSpinning() {
        val layers = Layers({ _, _, _, _, _, _ -> })
        val scale = 2.5f
        // Layer 10: progress bar scaling X 0 -> 1 at 2.5x device density with transform-origin (0, 4).
        val barWords = intArrayOf(
            scale.toRawBits(), 0, 0, scale.toRawBits(), 0, 0, 0f.toRawBits(), 4f.toRawBits(),
            0, 0, 1f.toRawBits(), 0, 1f.toRawBits(), 0, 1f.toRawBits(), 1f.toRawBits(), -1,
        ) + background
        // Layer 11: parallax hero translating Y 0 -> 80 points at 2.5x density (0 -> 200 px).
        val heroWords = intArrayOf(
            scale.toRawBits(), 0, 0, scale.toRawBits(), 0, 0, 50f.toRawBits(), 50f.toRawBits(),
            0, 0, 1f.toRawBits(), 0, 1f.toRawBits(), 0, 1f.toRawBits(), 1f.toRawBits(), -1,
        ) + background
        // Layer 12: view() entry card fading 0 -> 1, translating Y 40 -> 0 points, rotating 0 -> 90 deg.
        val cardWords = heroWords.copyOf()
        layers.set(10, IntBuffer.wrap(barWords), 0, barWords.size)
        layers.place(10, android.graphics.Rect(0, 0, 400, 20))
        layers.set(11, IntBuffer.wrap(heroWords), 0, heroWords.size)
        layers.set(12, IntBuffer.wrap(cardWords), 0, cardWords.size)
        layers.clock(0, 0)

        val barTracks = scrollTrack(3, scroller = 42, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 1f) +
            scrollTrack(17, scroller = 42, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 1f, to = 1f)
        val heroTracks = scrollTrack(2, scroller = 42, axis = 0, rangeA = 0f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 80f)
        val cardTracks = scrollTrack(0, scroller = 42, axis = 0, rangeA = 100f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 1f) +
            scrollTrack(2, scroller = 42, axis = 0, rangeA = 100f, rangeB = 200f, initialOffset = 0f, from = 40f, to = 0f) +
            scrollTrack(4, scroller = 42, axis = 0, rangeA = 100f, rangeB = 200f, initialOffset = 0f, from = 0f, to = 90f)
        layers.tracks(10, IntBuffer.wrap(barTracks), 0, barTracks.size)
        layers.tracks(11, IntBuffer.wrap(heroTracks), 0, heroTracks.size)
        layers.tracks(12, IntBuffer.wrap(cardTracks), 0, cardTracks.size)

        assertFalse(layers.sample(0L))
        assertFalse(layers.playing())
        assertEquals(0f, layers.node(10).scaleX, 0f)
        assertEquals(1f, layers.node(10).scaleY, 0f)
        assertEquals(0f, layers.node(10).pivotX, 1e-3f)
        assertEquals(10f, layers.node(10).pivotY, 1e-3f)
        assertFalse("scroll-bound scale never pins a blurry compositing layer", layers.node(10).useCompositingLayer)
        assertEquals(0f, layers.node(11).translationY, 1e-3f)
        assertEquals(0f, layers.node(12).alpha, 1e-4f)
        assertEquals(100f, layers.node(12).translationY, 1e-3f)
        assertEquals(0f, layers.node(12).rotationZ, 1e-3f)

        assertTrue(layers.scroll(42, 0f, 150f, 16_000_000L))
        assertFalse(layers.playing())
        assertEquals(0.75f, layers.node(10).scaleX, 1e-4f)
        assertEquals(1f, layers.node(10).scaleY, 1e-4f)
        assertFalse(layers.node(10).useCompositingLayer)
        assertEquals(150f, layers.node(11).translationY, 1e-3f)
        assertEquals(0.5f, layers.node(12).alpha, 1e-4f)
        assertEquals(50f, layers.node(12).translationY, 1e-3f)
        assertEquals(45f, layers.node(12).rotationZ, 1e-3f)

        assertTrue(layers.scroll(42, 0f, 200f, 32_000_000L))
        assertEquals(1f, layers.node(10).scaleX, 1e-4f)
        assertEquals(200f, layers.node(11).translationY, 1e-3f)
        assertEquals(1f, layers.node(12).alpha, 1e-4f)
        assertEquals(0f, layers.node(12).translationY, 1e-3f)
        assertEquals(90f, layers.node(12).rotationZ, 1e-3f)
    }
}
