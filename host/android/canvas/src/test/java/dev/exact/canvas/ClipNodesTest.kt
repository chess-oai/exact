package dev.exact.canvas

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.HardwareRenderer
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.RenderNode
import java.nio.IntBuffer
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ClipNodesTest {
    private fun f(v: Float) = v.toRawBits()

    private fun matrixOp(sx: Float = 1f, ky: Float = 0f, kx: Float = 0f, sy: Float = 1f, tx: Float = 0f, ty: Float = 0f) =
        intArrayOf(1, f(sx), f(ky), f(kx), f(sy), f(tx), f(ty))

    private fun rrectOp(color: Int, x: Float, y: Float, w: Float, h: Float, r: Float) =
        intArrayOf(2, color, f(x), f(y), f(w), f(h), f(r), f(r), f(r), f(r), f(r), f(r), f(r), f(r))

    private fun rectOp(color: Int, x: Float, y: Float, w: Float, h: Float) =
        rrectOp(color, x, y, w, h, 0f)

    private fun clipRRectOp(x: Float, y: Float, w: Float, h: Float, r: Float) =
        intArrayOf(4, f(x), f(y), f(w), f(h), f(r), f(r), f(r), f(r), f(r), f(r), f(r), f(r))

    // Backdrop filter (op 42): 1 step, saturate(0.0) (kind 2).
    private fun desaturateBackdrop(x: Float, y: Float, w: Float, h: Float) =
        intArrayOf(42, 1, 2, f(0f), f(x), f(y), f(w), f(h)) + IntArray(8)

    private fun renderNode(node: RenderNode, w: Int, h: Int): Bitmap {
        val drawn = HardwareRenderer::class.java.getDeclaredMethod(
            "createHardwareBitmap",
            RenderNode::class.java,
            Int::class.javaPrimitiveType,
            Int::class.javaPrimitiveType,
        ).invoke(null, node, w, h) as Bitmap
        return drawn.copy(Bitmap.Config.ARGB_8888, false)
    }

    @Test
    fun retainedClipNodesStayIsolatedAcrossRecordings() {
        val player = Player(emptyMap()).apply { width = 100; height = 100 }
        val nodeA = RenderNode("A").apply { setPosition(0, 0, 100, 100) }
        val opsA = matrixOp() + clipRRectOp(0f, 0f, 40f, 40f, 8f) + rectOp(Color.RED, 0f, 0f, 40f, 40f) + intArrayOf(6)
        player.replay(nodeA.beginRecording(100, 100), IntBuffer.wrap(opsA), 0, opsA.size)
        nodeA.endRecording()

        val nodeB = RenderNode("B").apply { setPosition(0, 0, 100, 100) }
        val opsB = matrixOp() + clipRRectOp(50f, 50f, 40f, 40f, 8f) + rectOp(Color.BLUE, 50f, 50f, 40f, 40f) + intArrayOf(6)
        player.replay(nodeB.beginRecording(100, 100), IntBuffer.wrap(opsB), 0, opsB.size)
        nodeB.endRecording()

        val bmpA = renderNode(nodeA, 100, 100)
        assertEquals("recording B must not clobber retained clip node in A", Color.RED, bmpA.getPixel(20, 20))
        assertEquals("rounded outline must clip corner (0,0)", Color.TRANSPARENT, bmpA.getPixel(0, 0))
        val bmpB = renderNode(nodeB, 100, 100)
        assertEquals(Color.BLUE, bmpB.getPixel(70, 70))
        assertEquals("rounded outline must clip corner (50,50)", Color.TRANSPARENT, bmpB.getPixel(50, 50))
        assertEquals("both root clips must be promoted", 2, player.clipNodes.promotedCount)
    }

    @Test
    fun promotedClipMatchesCanvasClipAcrossComplexContent() {
        val ops = matrixOp() +
            // 1. Overlapping translucent fills inside a promoted clip.
            clipRRectOp(4f, 4f, 40f, 40f, 10f) +
            rectOp(Color.argb(140, 255, 0, 0), 0f, 0f, 36f, 36f) +
            rectOp(Color.argb(140, 0, 0, 255), 12f, 12f, 36f, 36f) +
            intArrayOf(6) +
            // 2. Opacity layer (op 7) inside a promoted clip.
            clipRRectOp(52f, 4f, 40f, 40f, 8f) +
            intArrayOf(7, f(0.5f)) +
            rectOp(Color.GREEN, 52f, 4f, 30f, 30f) +
            rectOp(Color.MAGENTA, 64f, 16f, 30f, 30f) +
            intArrayOf(6, 6) +
            // 3. Nested promoted clips with a matrix translation between them.
            clipRRectOp(4f, 52f, 44f, 44f, 12f) +
            matrixOp(tx = 10f, ty = 58f) +
            clipRRectOp(0f, 0f, 32f, 32f, 8f) +
            rectOp(Color.CYAN, -4f, -4f, 40f, 40f) +
            intArrayOf(6, 6) +
            // 4. Backdrop filter (op 42) inside a promoted clip.
            matrixOp() +
            clipRRectOp(52f, 52f, 44f, 44f, 8f) +
            rectOp(Color.RED, 52f, 52f, 44f, 44f) +
            desaturateBackdrop(60f, 60f, 24f, 24f) +
            intArrayOf(6) +
            // 5. Filter (op 53: blur 2px) inside a promoted clip.
            clipRRectOp(100f, 4f, 44f, 44f, 10f) +
            intArrayOf(53, 9, f(104f), f(8f), f(36f), f(36f), 0, 1, 0, f(2f), f(2f)) +
            rectOp(Color.YELLOW, 108f, 12f, 28f, 28f) +
            intArrayOf(54, 6)

        val promotedPlayer = Player(emptyMap()).apply { width = 150; height = 100 }
        val promotedPage = RenderNode("promoted").apply { setPosition(0, 0, 150, 100) }
        promotedPlayer.replay(promotedPage.beginRecording(150, 100), IntBuffer.wrap(ops), 0, ops.size, into = null)
        promotedPage.endRecording()
        assertEquals("all 6 clips in root replay must be promoted", 6, promotedPlayer.clipNodes.promotedCount)

        val canvasPlayer = Player(emptyMap()).apply { width = 150; height = 100 }
        val canvasPage = RenderNode("canvas").apply { setPosition(0, 0, 150, 100) }
        canvasPlayer.replay(canvasPage.beginRecording(150, 100), IntBuffer.wrap(ops), 0, ops.size, into = canvasPage)
        canvasPage.endRecording()
        assertEquals("into != null replay must stay on canvas clipPath", 0, canvasPlayer.clipNodes.promotedCount)

        val expected = renderNode(canvasPage, 150, 100)
        val actual = renderNode(promotedPage, 150, 100)
        for (y in 0 until 100) {
            for (x in 0 until 150) {
                val e = expected.getPixel(x, y)
                val a = actual.getPixel(x, y)
                if (e != a) {
                    fail("promoted ClipNodes vs canvas clipPath mismatch at ($x,$y): expected #${Integer.toHexString(e)}, got #${Integer.toHexString(a)}")
                }
            }
        }
    }

    @Test
    @Config(sdk = [29])
    fun api29DoesNotPromoteClipNodes() {
        val player = Player(emptyMap()).apply { width = 100; height = 100 }
        val page = RenderNode("api29").apply { setPosition(0, 0, 100, 100) }
        val ops = matrixOp() + clipRRectOp(10f, 10f, 40f, 40f, 8f) + rectOp(Color.RED, 10f, 10f, 40f, 40f) + intArrayOf(6)
        player.replay(page.beginRecording(100, 100), IntBuffer.wrap(ops), 0, ops.size)
        page.endRecording()
        assertEquals("Android 10 (API 29) must not promote ClipNodes", 0, player.clipNodes.promotedCount)
    }

    @Test
    fun siblingAndNestedBackdropsPreserveClipNodeContent() {
        val player = Player(emptyMap()).apply { width = 100; height = 100 }

        val sibling = RenderNode("sibling").apply { setPosition(0, 0, 100, 100) }
        val siblingOps = matrixOp() +
            clipRRectOp(0f, 0f, 40f, 40f, 8f) +
            rectOp(Color.RED, 0f, 0f, 40f, 40f) +
            intArrayOf(6) +
            desaturateBackdrop(50f, 0f, 40f, 40f)
        player.replay(sibling.beginRecording(100, 100), IntBuffer.wrap(siblingOps), 0, siblingOps.size)
        sibling.endRecording()
        assertEquals(Color.RED, renderNode(sibling, 100, 100).getPixel(20, 20))

        val nested = RenderNode("nested").apply { setPosition(0, 0, 100, 100) }
        val nestedOps = matrixOp() +
            clipRRectOp(10f, 10f, 80f, 80f, 8f) +
            rectOp(Color.RED, 10f, 10f, 80f, 80f) +
            desaturateBackdrop(20f, 20f, 40f, 40f) +
            intArrayOf(6)
        player.replay(nested.beginRecording(100, 100), IntBuffer.wrap(nestedOps), 0, nestedOps.size)
        nested.endRecording()
        val px = renderNode(nested, 100, 100).getPixel(40, 40)
        assertEquals("desaturated red must be grey", Color.red(px), Color.green(px))
        assertEquals("desaturated red must be grey", Color.green(px), Color.blue(px))
        assertTrue("desaturated red must be non-black", Color.red(px) > 20)
    }

    @Test
    fun scrollGroupInsideRoundedClipDrawsAtClipCoordinates() {
        val groupNode = RenderNode("group")
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            group = { groupNode }
        }
        val page = RenderNode("page").apply { setPosition(0, 0, 100, 100) }
        val ops = matrixOp() +
            clipRRectOp(0f, 60f, 100f, 30f, 8f) +
            intArrayOf(20, 1) +
            matrixOp() +
            rectOp(Color.RED, 0f, 60f, 100f, 30f) +
            intArrayOf(21, 6)
        player.replay(page.beginRecording(100, 100), IntBuffer.wrap(ops), 0, ops.size)
        page.endRecording()
        assertEquals(Color.RED, renderNode(page, 100, 100).getPixel(50, 75))
    }

    @Test
    fun paintedOriginsInsideClipNodePreservesAllFourClipEdgesAndSiblings() {
        // 1. Hosted view (10,10)-(50,50) inside radius-8 ClipNodes at (30,30)-(70,70):
        // visible rect must be clipped on left and top to (30,30)-(50,50), matching canvas clip.
        val origins = PaintedOrigins().apply { hasHostedViews = true }
        val hosted = RenderNode("hosted").apply { setPosition(0, 0, 40, 40) }
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            this.origins = origins
            density = { 1f }
            native = { id -> if (id == 7) hosted else null }
        }
        val page = RenderNode("page").apply { setPosition(0, 0, 100, 100) }
        val nativeOp = intArrayOf(28, 7, 0, f(10f), f(10f), f(40f), f(40f)) + IntArray(8) + intArrayOf(0)
        val ops = matrixOp() +
            clipRRectOp(30f, 30f, 40f, 40f, 8f) +
            nativeOp +
            intArrayOf(6)
        player.replay(page.beginRecording(100, 100), IntBuffer.wrap(ops), 0, ops.size)
        page.endRecording()

        val localToReader = Matrix()
        val visible = RectF(0f, 0f, 40f, 40f)
        assertTrue(origins.transform(hosted, localToReader, visible))
        assertEquals("clip left edge must trim hosted view visible rect", RectF(30f, 30f, 50f, 50f), visible)

        // 2. Scroll group closing inside an open ClipNodes must not overwrite root placements.
        val origins2 = PaintedOrigins().apply { hasHostedViews = true }
        val rootSibling = RenderNode("root-sibling").apply { setPosition(0, 0, 10, 10) }
        val inGroupHosted = RenderNode("in-group-hosted").apply { setPosition(0, 0, 10, 10) }
        val groupNode = RenderNode("scroll-group")
        val player2 = Player(emptyMap()).apply {
            width = 100; height = 100
            this.origins = origins2
            density = { 1f }
            group = { groupNode }
            native = { id -> when (id) { 1 -> rootSibling; 2 -> inGroupHosted; else -> null } }
        }
        val page2 = RenderNode("page2").apply { setPosition(0, 0, 100, 100) }
        val siblingOp = intArrayOf(28, 1, 0, f(4f), f(4f), f(10f), f(10f)) + IntArray(8) + intArrayOf(0)
        val groupHostedOp = intArrayOf(28, 2, 0, f(20f), f(20f), f(10f), f(10f)) + IntArray(8) + intArrayOf(0)
        val ops2 = matrixOp() +
            siblingOp +
            clipRRectOp(10f, 10f, 80f, 80f, 8f) +
            intArrayOf(20, 1) +
            matrixOp() +
            groupHostedOp +
            intArrayOf(21, 6)
        player2.replay(page2.beginRecording(100, 100), IntBuffer.wrap(ops2), 0, ops2.size)
        page2.endRecording()

        val siblingPt = FloatArray(2)
        val siblingMat = Matrix()
        assertTrue("root sibling before ClipNodes must remain placed", origins2.transform(rootSibling, siblingMat))
        siblingMat.mapPoints(siblingPt)
        assertEquals(4f, siblingPt[0], 1e-2f)
        assertEquals(4f, siblingPt[1], 1e-2f)

        val groupPt = FloatArray(2)
        val groupMat = Matrix()
        assertTrue("hosted view inside scroll group inside ClipNodes must remain placed", origins2.transform(inGroupHosted, groupMat))
        groupMat.mapPoints(groupPt)
        assertEquals(20f, groupPt[0], 1e-2f)
        assertEquals(20f, groupPt[1], 1e-2f)
    }

    @Test
    fun clipNodesRejectsFractionalNonUniformRotatedFloatMismatchAndSoftware() {
        val clipNodes = ClipNodes()
        val root = RenderNode("root").apply { setPosition(0, 0, 200, 200) }
        val outerCanvas = root.beginRecording(200, 200)
        val identity = Matrix()

        assertFalse(clipNodes.tryPush(outerCanvas, identity, RectF(10.5f, 10.5f, 50.5f, 50.5f), 8f, 8f, 1, null))
        assertFalse(clipNodes.tryPush(outerCanvas, identity, RectF(10.01f, 10f, 50f, 50f), 8f, 8f, 1, null))
        val nonUniform = Matrix().apply { setScale(2f, 3f) }
        assertFalse(clipNodes.tryPush(outerCanvas, nonUniform, RectF(0f, 0f, 20f, 20f), 4f, 4f, 1, null))
        val hugeScale = Matrix().apply { setScale(65536f, 65536f) }
        assertFalse(
            clipNodes.tryPush(
                outerCanvas,
                hugeScale,
                RectF(0f, 0f, 64f / 65536f, 64f / 65536f),
                32f / 65536f,
                8f / 65536f,
                1,
                null,
            ),
        )
        // Float vs double mismatch: at sx=1.25, tx=-20_971_520, x=2^24+4 maps differently in float vs double.
        val floatMismatch = Matrix().apply { setScale(1.25f, 1.25f); postTranslate(-20_971_520f, 0f) }
        assertFalse(
            clipNodes.tryPush(
                outerCanvas,
                floatMismatch,
                RectF(16_777_220f, 0f, 16_777_236f, 20f),
                4f,
                4f,
                1,
                null,
            ),
        )
        // Extreme coordinates where float loses corner radius: tx=-2^28, local x=2^28, r=8.
        val extremeMat = Matrix().apply { setTranslate(-268_435_456f, 0f) }
        assertFalse(
            clipNodes.tryPush(
                outerCanvas,
                extremeMat,
                RectF(268_435_456f, 0f, 268_435_496f, 40f),
                8f,
                8f,
                1,
                null,
            ),
        )
        // Clip extending outside the caller's outer canvas clip bounds must fall back.
        outerCanvas.save()
        outerCanvas.clipRect(0, 0, 25, 100)
        assertFalse(clipNodes.tryPush(outerCanvas, identity, RectF(10f, 10f, 60f, 60f), 8f, 8f, 1, null))
        outerCanvas.restore()
        // Radii that overlap: Skia shrinks them in the path's coordinates.
        assertFalse(clipNodes.tryPush(outerCanvas, identity, RectF(0f, 0f, 20f, 10f), 8f, 8f, 1, null))
        val rotated = Matrix().apply { setRotate(15f) }
        assertFalse(clipNodes.tryPush(outerCanvas, rotated, RectF(0f, 0f, 20f, 20f), 4f, 4f, 1, null))
        val swCanvas = Canvas(Bitmap.createBitmap(40, 40, Bitmap.Config.ARGB_8888))
        assertFalse(clipNodes.tryPush(swCanvas, identity, RectF(0f, 0f, 20f, 20f), 4f, 4f, 1, null))
        root.endRecording()
    }

    @Test
    fun largeTranslationInsideClipNodesKeepsExactPlacement() {
        val bigTx = 16_777_216f
        val bigOps = matrixOp() +
            clipRRectOp(1f, 0f, 30f, 30f, 4f) +
            matrixOp(tx = -bigTx, ty = 0f) +
            rectOp(Color.RED, bigTx + 4f, 4f, 10f, 10f) +
            intArrayOf(6)
        val bigPage = RenderNode("big-tx").apply { setPosition(0, 0, 40, 40) }
        val bigPlayer = Player(emptyMap()).apply { width = 40; height = 40 }
        bigPlayer.replay(bigPage.beginRecording(40, 40), IntBuffer.wrap(bigOps), 0, bigOps.size)
        bigPage.endRecording()
        val bigBmp = renderNode(bigPage, 40, 40)
        assertEquals("x=3 must stay transparent (exact start at x=4)", Color.TRANSPARENT, bigBmp.getPixel(3, 8))
        assertEquals("x=4 must be red without -2^24 - 1 shift rounding", Color.RED, bigBmp.getPixel(4, 8))
    }

    @Test
    fun earlyExitAndExceptionInsideClipFilterUnwindCleanlyAndPreserveDrawnContent() {
        val groupNode = RenderNode("group")
        var throwOnImage = false
        val player = Player(emptyMap()).apply {
            width = 100; height = 100
            group = { groupNode }
            image = { if (throwOnImage) throw IllegalStateException("boom") else null }
        }
        val earlyOps = matrixOp() +
            intArrayOf(20, 1) +
            intArrayOf(53, 9, f(10f), f(10f), f(40f), f(40f), 0, 1, 0, f(4f), f(4f)) +
            rectOp(Color.RED, 10f, 10f, 30f, 30f)
        val page = RenderNode("early").apply { setPosition(0, 0, 100, 100) }
        player.replay(page.beginRecording(100, 100), IntBuffer.wrap(earlyOps), 0, earlyOps.size)
        page.endRecording()

        // Throw inside CLIP_RRECT after drawing a red rect: finally must restore saveCount,
        // unwind filters/clipNodes, and draw what the clip had already painted into the page.
        throwOnImage = true
        val throwOps = matrixOp() +
            clipRRectOp(10f, 10f, 80f, 80f, 8f) +
            rectOp(Color.RED, 10f, 10f, 80f, 80f) +
            intArrayOf(53, 9, f(10f), f(10f), f(40f), f(40f), 0, 1, 0, f(4f), f(4f)) +
            intArrayOf(8, 1, f(10f), f(10f), f(20f), f(20f))
        val failPage = RenderNode("fail").apply { setPosition(0, 0, 100, 100) }
        val failCanvas = failPage.beginRecording(100, 100)
        val initialSaveCount = failCanvas.saveCount
        try {
            player.replay(failCanvas, IntBuffer.wrap(throwOps), 0, throwOps.size)
            fail("expected exception from image callback")
        } catch (_: IllegalStateException) {
            // expected
        } finally {
            assertEquals("replay finally must restore canvas saveCount after throw", initialSaveCount, failCanvas.saveCount)
            failPage.endRecording()
        }
        throwOnImage = false
        assertEquals("content drawn before throw inside ClipNodes must be preserved", Color.RED, renderNode(failPage, 100, 100).getPixel(60, 60))

        val page2 = RenderNode("after").apply { setPosition(0, 0, 100, 100) }
        val normalOps = matrixOp() + rectOp(Color.BLUE, 0f, 0f, 40f, 40f)
        player.replay(page2.beginRecording(100, 100), IntBuffer.wrap(normalOps), 0, normalOps.size)
        page2.endRecording()
        assertEquals(Color.BLUE, renderNode(page2, 100, 100).getPixel(20, 20))

        val clipNodes = ClipNodes()
        val root = RenderNode("root").apply { setPosition(0, 0, 100, 100) }
        val outer = root.beginRecording(100, 100)
        assertTrue(clipNodes.tryPush(outer, Matrix(), RectF(10f, 10f, 50f, 50f), 8f, 8f, 1, null))
        assertNotNull(clipNodes.activeCanvas)
        assertNotNull(clipNodes.activeNode)
        clipNodes.pop(Matrix())
        assertNull(clipNodes.activeCanvas)
        assertNull(clipNodes.activeNode)
        root.endRecording()
    }
}
