package dev.exact.canvas

import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.view.Choreographer
import android.view.FrameMetrics
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.Window
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs

/**
 * In-process scroll-feel recorder for development agent probes (`verify android` scrolling probe,
 * `host/android/feel/`). Uses only public Android SDK APIs (`Choreographer`, `FrameMetrics`,
 * `MotionEvent`, `EdgeEffect`, `ViewConfiguration`). Active only while explicitly started by
 * [AgentDrive] under `EXACT_AGENT`; production bakes never start it and normal launches pay zero
 * overhead when [ExactView.scrollFeel] is null.
 */
internal class ScrollFeel(
    private val activity: ExactActivity,
    private val view: ExactView,
    private val targetId: Int,
    private val fallbackHeightDp: Float,
) {
    private val t0 = System.nanoTime()
    private val wall0 = System.currentTimeMillis()
    private val density = Device.scale(view.context).coerceAtLeast(1f)
    private val choreographer = Choreographer.getInstance()
    private val frames = ArrayList<JSONObject>(512)
    private val touches = ArrayList<JSONObject>(512)
    private val metrics = ArrayList<JSONObject>(512)
    private val metricsLock = Any()

    private var active = false
    private var prevFrameNs = 0L
    private var prevOy = Float.NaN
    private var lastMotionNs = t0
    private var lastMode = Scrolling.IDLE
    private var lastOy = 0f
    private var lastMinY = 0f
    private var lastMaxY = 0f
    private var lastStretchTop = 0f
    private var lastStretchBottom = 0f
    private var droppedFrames = 0
    private var droppedTouches = 0
    private var droppedMetrics = 0
    private var platformDroppedMetrics = 0L
    private var metricsThread: HandlerThread? = null
    private var attachedWindow: Window? = null

    private val frameCallback = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (!active) return
            sampleFrame(frameTimeNanos)
            choreographer.postFrameCallback(this)
        }
    }

    private val metricsListener = Window.OnFrameMetricsAvailableListener { _, m, drop ->
        val intended = m.getMetric(FrameMetrics.INTENDED_VSYNC_TIMESTAMP)
        val vsync = m.getMetric(FrameMetrics.VSYNC_TIMESTAMP)
        val total = m.getMetric(FrameMetrics.TOTAL_DURATION)
        val input = m.getMetric(FrameMetrics.INPUT_HANDLING_DURATION)
        val anim = m.getMetric(FrameMetrics.ANIMATION_DURATION)
        val layout = m.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION)
        val draw = m.getMetric(FrameMetrics.DRAW_DURATION)
        val sync = m.getMetric(FrameMetrics.SYNC_DURATION)
        val issue = m.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION)
        val deadline = if (Build.VERSION.SDK_INT >= 31) m.getMetric(FrameMetrics.DEADLINE) else 0L
        val gpu = if (Build.VERSION.SDK_INT >= 31) m.getMetric(FrameMetrics.GPU_DURATION) else -1L
        val ui = input.coerceAtLeast(0L) + anim.coerceAtLeast(0L) + layout.coerceAtLeast(0L) + draw.coerceAtLeast(0L)
        val rt = sync.coerceAtLeast(0L) + issue.coerceAtLeast(0L)
        recordMetric(intended, vsync, total, ui, rt, deadline, gpu, drop)
    }

    fun start(): JSONObject {
        if (active) return JSONObject().put("started", true).put("hello", hello(activity, view, wall0))
        active = true
        view.scrollFeel = this
        val window = activity.window
        if (window != null) {
            val thread = HandlerThread("exact-feel-metrics").apply { start() }
            metricsThread = thread
            attachedWindow = window
            try {
                window.addOnFrameMetricsAvailableListener(metricsListener, Handler(thread.looper))
            } catch (_: RuntimeException) {
                attachedWindow = null
                thread.quitSafely()
                metricsThread = null
            }
        }
        choreographer.postFrameCallback(frameCallback)
        return JSONObject().put("started", true).put("hello", hello(activity, view, wall0))
    }

    /** Record one raw touch reaching [ExactView] while the probe is active. */
    fun touch(e: MotionEvent) {
        if (!active) return
        val ph = when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> "down"
            MotionEvent.ACTION_MOVE -> "move"
            MotionEvent.ACTION_UP -> "up"
            MotionEvent.ACTION_CANCEL -> "cancel"
            else -> return
        }
        val now = System.nanoTime()
        lastMotionNs = now
        if (touches.size >= MAX_RECORDS) {
            droppedTouches++
            return
        }
        touches.add(
            JSONObject()
                .put("t", round4((now - t0) / 1e9))
                .put("ph", ph)
                .put("x", round2((e.x / density).toDouble()))
                .put("y", round2((e.y / density).toDouble())),
        )
    }

    internal fun recordMetric(
        intendedNs: Long,
        vsyncNs: Long,
        totalNs: Long,
        uiNs: Long,
        rtNs: Long,
        deadlineNs: Long,
        gpuNs: Long,
        drop: Int,
    ) {
        synchronized(metricsLock) {
            if (drop > 0) platformDroppedMetrics += drop.toLong()
            if (intendedNs <= 0L) return
            if (metrics.size >= MAX_RECORDS) {
                droppedMetrics++
                return
            }
            val row = JSONObject()
                .put("t", round4((intendedNs - t0) / 1e9))
                .put("vsyncDelayMs", round2((vsyncNs - intendedNs).coerceAtLeast(0L) / 1e6))
                .put("totalMs", round2(totalNs.coerceAtLeast(0L) / 1e6))
                .put("uiMs", round2(uiNs.coerceAtLeast(0L) / 1e6))
                .put("rtMs", round2(rtNs.coerceAtLeast(0L) / 1e6))
            if (deadlineNs > 0L) row.put("deadlineMs", round2(deadlineNs / 1e6))
            if (gpuNs >= 0L) row.put("gpuMs", round2(gpuNs / 1e6))
            if (drop > 0) row.put("dropped", drop)
            metrics.add(row)
        }
    }

    internal fun sampleFrame(frameTimeNanos: Long) {
        val dtMs = if (prevFrameNs > 0L && frameTimeNanos > prevFrameNs) (frameTimeNanos - prevFrameNs) / 1e6 else 0.0
        prevFrameNs = frameTimeNanos
        val scrolling = view.scrolling
        val s = scrolling.scroller(targetId)
        val px = if (s != null && s.pxScale > 0f) s.pxScale else density
        val ox = if (s == null) 0f else if (s.told) scrolling.currentPointsOf(s, true) else s.at(true) / px
        val oy = if (s == null) lastOy else if (s.told) scrolling.currentPointsOf(s, false) else s.at(false) / px
        val minY = if (s == null) lastMinY else if (s.told) s.minPointsY else s.minY / px
        val maxY = if (s == null) lastMaxY else if (s.told) s.maxPointsY else s.maxY / px
        val bh = if (s != null && s.port.height() > 0f) s.port.height() / px else fallbackHeightDp
        val mode = scrolling.currentMode
        val stretchTop = if (s != null && Scrolling.STRETCH) (s.edges[Scrolling.TOP]?.distance ?: 0f) else 0f
        val stretchBottom = if (s != null && Scrolling.STRETCH) (s.edges[Scrolling.BOTTOM]?.distance ?: 0f) else 0f
        val pendY = if (s != null) s.pendY / px else 0f
        val node = s?.node == true

        val moved = (!prevOy.isNaN() && abs(oy - prevOy) > 0.05f) ||
            mode == Scrolling.DRAGGING || mode == Scrolling.FLINGING ||
            stretchTop > 0.001f || stretchBottom > 0.001f || view.touchDown
        prevOy = oy
        lastMode = mode
        lastOy = oy
        lastMinY = minY
        lastMaxY = maxY
        lastStretchTop = stretchTop
        lastStretchBottom = stretchBottom
        if (moved) lastMotionNs = frameTimeNanos

        // Keep frames during active motion plus a 350 ms tail so lift and settle edges stay complete.
        val keep = moved || frames.isEmpty() || (frameTimeNanos - lastMotionNs) <= TAIL_NS
        if (!keep) return
        if (frames.size >= MAX_RECORDS) {
            droppedFrames++
            return
        }
        frames.add(
            JSONObject()
                .put("t", round4((frameTimeNanos - t0) / 1e9))
                .put("dt", round2(dtMs))
                .put("ox", round2(ox.toDouble()))
                .put("oy", round2(oy.toDouble()))
                .put("minY", round2(minY.toDouble()))
                .put("maxY", round2(maxY.toDouble()))
                .put("bh", round2(bh.toDouble()))
                .put("ch", round2((bh + (maxY - minY).coerceAtLeast(0f)).toDouble()))
                .put("mode", mode)
                .put("down", if (view.touchDown) 1 else 0)
                .put("mv", if (moved) 1 else 0)
                .put("st", round4(stretchTop.toDouble()))
                .put("sb", round4(stretchBottom.toDouble()))
                .put("pendY", round2(pendY.toDouble()))
                .put("node", node),
        )
    }

    fun status(): JSONObject {
        val now = System.nanoTime()
        val metricCount = synchronized(metricsLock) { metrics.size }
        return JSONObject()
            .put("active", active)
            .put("t", round4((now - t0) / 1e9))
            .put("mode", lastMode)
            .put("oy", round2(lastOy.toDouble()))
            .put("minY", round2(lastMinY.toDouble()))
            .put("maxY", round2(lastMaxY.toDouble()))
            .put("stretchTop", round4(lastStretchTop.toDouble()))
            .put("stretchBottom", round4(lastStretchBottom.toDouble()))
            .put("quietMs", ((now - lastMotionNs).coerceAtLeast(0L) / 1_000_000L))
            .put("frames", frames.size)
            .put("metrics", metricCount)
            .put("touches", touches.size)
    }

    fun stop(): JSONObject {
        val wasActive = active
        active = false
        if (view.scrollFeel === this) view.scrollFeel = null
        choreographer.removeFrameCallback(frameCallback)
        attachedWindow?.let { w ->
            try { w.removeOnFrameMetricsAvailableListener(metricsListener) } catch (_: IllegalArgumentException) {}
        }
        attachedWindow = null
        metricsThread?.let { t ->
            t.quitSafely()
            try { t.join(500) } catch (_: InterruptedException) { Thread.currentThread().interrupt() }
        }
        metricsThread = null

        val out = JSONObject()
            .put("stopped", wasActive)
            .put("hello", hello(activity, view, wall0))
            .put("frames", JSONArray(frames))
            .put("touches", JSONArray(touches))
            .put("droppedFrames", droppedFrames)
            .put("droppedTouches", droppedTouches)
        synchronized(metricsLock) {
            out.put("metrics", JSONArray(metrics))
            out.put("droppedMetrics", droppedMetrics)
            out.put("platformDroppedMetrics", platformDroppedMetrics)
        }
        return out
    }

    companion object {
        private const val MAX_RECORDS = 4000
        private const val TAIL_NS = 350_000_000L

        fun hello(activity: ExactActivity, view: ExactView, wallMs: Long = System.currentTimeMillis()): JSONObject {
            val density = Device.scale(view.context).coerceAtLeast(1f)
            val display = view.display
            val refreshHz = display?.refreshRate?.takeIf { it > 0f } ?: 60f
            var maxHz = refreshHz
            val mode = display?.mode
            if (display != null && mode != null) {
                for (m in display.supportedModes) {
                    if (m.physicalWidth == mode.physicalWidth && m.physicalHeight == mode.physicalHeight) {
                        maxHz = maxOf(maxHz, m.refreshRate)
                    }
                }
            }
            val loc = IntArray(2).also(view::getLocationOnScreen)
            val dm = view.resources.displayMetrics
            val vc = ViewConfiguration.get(view.context)
            return JSONObject()
                .put("api", Build.VERSION.SDK_INT)
                .put("model", Build.MODEL ?: "Android")
                .put("wall", wallMs)
                .put("density", round3(density.toDouble()))
                .put("refreshHz", round2(refreshHz.toDouble()))
                .put("maxFps", round2(maxHz.toDouble()))
                .put("displayId", display?.displayId ?: 0)
                .put("viewOnScreen", JSONArray(listOf(loc[0], loc[1])))
                .put("viewPx", JSONArray(listOf(view.width, view.height)))
                .put("viewportDp", JSONArray(listOf(round2(view.width / density.toDouble()), round2(view.height / density.toDouble()))))
                .put("screenPx", JSONArray(listOf(dm.widthPixels, dm.heightPixels)))
                .put("slopDp", round2(vc.scaledTouchSlop / density.toDouble()))
                .put("minFlingDpPerS", round1(vc.scaledMinimumFlingVelocity / density.toDouble()))
                .put("maxFlingDpPerS", round1(vc.scaledMaximumFlingVelocity / density.toDouble()))
                .put("stretchSupported", Scrolling.STRETCH)
        }

        private fun round1(v: Double): Double = if (v.isFinite()) kotlin.math.round(v * 10.0) / 10.0 else 0.0
        private fun round2(v: Double): Double = if (v.isFinite()) kotlin.math.round(v * 100.0) / 100.0 else 0.0
        private fun round3(v: Double): Double = if (v.isFinite()) kotlin.math.round(v * 1000.0) / 1000.0 else 0.0
        private fun round4(v: Double): Double = if (v.isFinite()) kotlin.math.round(v * 10000.0) / 10000.0 else 0.0
    }
}
