package com.golddesk.mobile.orderflow

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import com.golddesk.mobile.chart.ChartModel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlin.math.abs

/**
 * The session's volume profile on the chart's right edge: a thin histogram
 * (the widest row is a fifth of the plot) with the point of control as a
 * solid line and the value area's high and low as dashed lines, each named
 * at the right edge.
 *
 * The engine runs off the main thread and at most once every [REFRESH_MS];
 * drawing only reads the last result, moved by any change of the alignment
 * offset since.
 */
class ProfilePainter(private val density: Float) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile private var model = ProfileModel.EMPTY
    @Volatile private var lastStartMs = 0L
    @Volatile private var lastChanges = -1L
    @Volatile private var running = false

    private val label = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 9.5f * density
        typeface = android.graphics.Typeface.DEFAULT_BOLD
        textAlign = android.graphics.Paint.Align.RIGHT
    }
    private val dash = PathEffect.dashPathEffect(floatArrayOf(5f * density, 3f * density))

    fun draw(drawScope: DrawScope, chart: ChartModel, store: OrderFlowStore, offset: Double, neutral: Color) {
        val meta = store.latestMeta() ?: return
        refresh(store, meta, offset)
        val m = model.let { it.shifted(offset - it.offset) }
        if (m.isEmpty) return
        val st = chart.state
        val plotW = st.plotWidth
        val plotH = st.plotHeight
        val rowH = abs(st.yOf(m.rows[0].price) - st.yOf(m.rows[0].price + m.tick)).coerceAtLeast(1f)
        val bars = ProfileModel.bars(m.rows, m.maxVolume, plotW, plotW * WIDTH_SHARE, { st.yOf(it) }, rowH)
        val fill = neutral.copy(alpha = 0.35f)
        for (b in bars) {
            if (b.bottom < 0f || b.top > plotH) continue
            drawScope.drawRect(fill, Offset(b.left, b.top), androidx.compose.ui.geometry.Size(b.right - b.left, b.bottom - b.top))
        }
        line(drawScope, "POC", m.poc + m.tick / 2, st.yOf(m.poc + m.tick / 2), plotW, plotH, neutral, false)
        line(drawScope, "VAH", m.vah + m.tick / 2, st.yOf(m.vah + m.tick / 2), plotW, plotH, neutral, true)
        line(drawScope, "VAL", m.`val` + m.tick / 2, st.yOf(m.`val` + m.tick / 2), plotW, plotH, neutral, true)
    }

    private fun line(s: DrawScope, name: String, price: Double, y: Float, plotW: Float, plotH: Float, colour: Color, dashed: Boolean) {
        if (!price.isFinite() || y < 0f || y > plotH) return
        s.drawLine(colour, Offset(0f, y), Offset(plotW, y), 1.5f * density, pathEffect = if (dashed) dash else null)
        label.color = colour.toArgb()
        s.drawContext.canvas.nativeCanvas.drawText(name, plotW - 4f * density, y - 3f * density, label)
    }

    /** Starts a recompute when the data has changed and the last one is old enough. */
    private fun refresh(store: OrderFlowStore, meta: OfMeta, offset: Double) {
        val now = System.currentTimeMillis()
        if (running || now - lastStartMs < REFRESH_MS) return
        val changes = store.changes
        if (changes == lastChanges && model.offset == offset) return
        val bars = store.read { ProfileRequests.session(List(barCount) { bar(it) }) }
        lastStartMs = now
        lastChanges = changes
        if (bars.isEmpty()) { model = ProfileModel.EMPTY; return }
        running = true
        scope.launch {
            try {
                val tick = bars.maxOf { it.tick }.coerceAtLeast(1)
                val reply = runCatching { OrderFlowEngine.evaluate(ProfileRequests.profile(bars, tick)) }.getOrNull()
                model = ProfileModel.parse(reply, meta, offset)
            } finally {
                running = false
            }
        }
    }

    companion object {
        /** The widest row, as a share of the plot's width. */
        const val WIDTH_SHARE = 0.20f
        const val REFRESH_MS = 2_000L
    }
}
