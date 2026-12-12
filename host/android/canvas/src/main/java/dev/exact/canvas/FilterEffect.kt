package dev.exact.canvas

import android.graphics.RenderEffect
import java.nio.IntBuffer

/**
 * Op 53's functions from their count at [at] (`canvas/filter.rs`), each over the last's result, as one RenderEffect in
 * the pixels the linear map `[a c; b d]` takes a local unit into: the box's matrix into device pixels, or a scale into
 * the box's own space. A blur's sigmas scale by the length the map gives each axis, a drop shadow's offset by the map.
 */
@android.annotation.TargetApi(31)
internal fun filterEffect(w: IntBuffer, at: Int, a: Float, c: Float, b: Float, d: Float): RenderEffect? {
    fun f(i: Int) = java.lang.Float.intBitsToFloat(w.get(i))
    val sx = Math.hypot(a.toDouble(), b.toDouble()).toFloat(); val sy = Math.hypot(c.toDouble(), d.toDouble()).toFloat()
    var effect: RenderEffect? = null
    var i = at + 1
    repeat(w.get(at)) {
        when (w.get(i)) {
            0 -> { effect = blurEffect(f(i + 1) * sx, f(i + 2) * sy, effect); i += 3 }
            1 -> {
                effect = colorEffect(android.graphics.ColorMatrixColorFilter(FloatArray(20) { k -> f(i + 1 + k) }), effect)
                i += 21
            }
            else -> {
                // A drop shadow: the alpha in the shadow's colour, blurred and moved, under what it shadows.
                val s = f(i + 1); val dx = f(i + 2); val dy = f(i + 3)
                val tint = android.graphics.PorterDuffColorFilter(w.get(i + 4), android.graphics.PorterDuff.Mode.SRC_IN)
                val shadow = RenderEffect.createOffsetEffect(
                    a * dx + c * dy, b * dx + d * dy, blurEffect(s * sx, s * sy, colorEffect(tint, effect))!!)
                val above = effect ?: RenderEffect.createOffsetEffect(0f, 0f)
                effect = RenderEffect.createBlendModeEffect(shadow, above, android.graphics.BlendMode.SRC_OVER)
                i += 5
            }
        }
    }
    return effect
}

@android.annotation.TargetApi(31)
private fun colorEffect(f: android.graphics.ColorFilter, input: RenderEffect?) =
    if (input == null) RenderEffect.createColorFilterEffect(f)
    else RenderEffect.createColorFilterEffect(f, input)

/** A Gaussian blur of these sigmas (pixels) over [input], transparent past its edge as CSS's is. */
@android.annotation.TargetApi(31)
private fun blurEffect(sx: Float, sy: Float, input: RenderEffect?): RenderEffect? {
    // Skia's blur takes a radius: sigma = 0.57735 r + 0.5.
    val rx = ((sx - 0.5f) / 0.57735f).coerceAtLeast(0f); val ry = ((sy - 0.5f) / 0.57735f).coerceAtLeast(0f)
    if (rx == 0f && ry == 0f) return input
    val decal = android.graphics.Shader.TileMode.DECAL
    return if (input == null) RenderEffect.createBlurEffect(rx, ry, decal)
    else RenderEffect.createBlurEffect(rx, ry, input, decal)
}
