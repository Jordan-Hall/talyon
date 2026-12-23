package com.golddesk.mobile.chart

import android.graphics.Paint
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/**
 * Studies that cannot share the price scale and so get a pane of their own
 * under the chart: RSI, MACD, volume. They share the x-axis and every pan and
 * zoom with the price pane, which is the whole point of putting them there.
 */
data class SubChart(val kind: String, val period: Int = 14) {
    val id: String get() = "$kind:$period"
    val label: String get() = when (kind) {
        MACD -> "MACD 12/26/9"
        VOLUME -> "Volume"
        ATR -> "ATR $period"
        STOCH -> "Stochastic $period"
        ADX -> "ADX $period"
        CVD -> "CVD"
        else -> "RSI $period"
    }

    companion object {
        const val RSI = "rsi"
        const val MACD = "macd"
        const val VOLUME = "volume"
        const val ATR = "atr"
        const val STOCH = "stoch"
        const val ADX = "adx"
        const val CVD = "cvd"

        val PRESETS = listOf(
            SubChart(RSI, 14),
            SubChart(MACD),
            SubChart(VOLUME),
            SubChart(ATR, 14),
            SubChart(STOCH, 14),
            SubChart(ADX, 14),
            SubChart(CVD, 1),
        )

        private val KINDS = setOf(RSI, MACD, VOLUME, ATR, STOCH, ADX, CVD)

        /** Anything not recognised is dropped: a stored string is user data. */
        fun parse(s: String): List<SubChart> = s.split(',').mapNotNull { spec ->
            val bits = spec.trim().split(':')
            if (bits.size != 2 || bits[0] !in KINDS) return@mapNotNull null
            bits[1].toIntOrNull()?.takeIf { it in 1..500 }?.let { SubChart(bits[0], it) }
        }

        fun serialise(list: List<SubChart>): String = list.joinToString(",") { it.id }
    }
}

private val RsiColor = Color(0xFFB07CE8)
private val MacdColor = Color(0xFF4DA3FF)
private val SignalColor = Color(0xFFE0A106)
private val UpBar = Color(0xFF3FBF7F)
private val DownBar = Color(0xFFE0524F)
private val PaneGrid = Color(0x2239424F)

/** Wilder's RSI. Index 0..period-1 are NaN. */
fun rsi(closes: DoubleArray, size: Int, period: Int): DoubleArray {
    val out = DoubleArray(size) { Double.NaN }
    if (size <= period) return out
    var gain = 0.0
    var loss = 0.0
    for (i in 1..period) {
        val d = closes[i] - closes[i - 1]
        if (d >= 0) gain += d else loss -= d
    }
    gain /= period
    loss /= period
    out[period] = rsiOf(gain, loss)
    for (i in period + 1 until size) {
        val d = closes[i] - closes[i - 1]
        gain = (gain * (period - 1) + if (d > 0) d else 0.0) / period
        loss = (loss * (period - 1) + if (d < 0) -d else 0.0) / period
        out[i] = rsiOf(gain, loss)
    }
    return out
}

private fun rsiOf(gain: Double, loss: Double): Double =
    if (loss <= 0.0) 100.0 else 100.0 - 100.0 / (1.0 + gain / loss)

/** MACD line, signal line and histogram. */
fun macd(closes: DoubleArray, size: Int, fast: Int = 12, slow: Int = 26, signal: Int = 9): Triple<DoubleArray, DoubleArray, DoubleArray> {
    val f = ema(closes, size, fast)
    val s = ema(closes, size, slow)
    val line = DoubleArray(size) { i -> if (f[i].isNaN() || s[i].isNaN()) Double.NaN else f[i] - s[i] }
    // the signal is an EMA of the line, so it only starts where the line does
    val firstValid = line.indexOfFirst { !it.isNaN() }
    val sig = DoubleArray(size) { Double.NaN }
    if (firstValid >= 0 && size - firstValid > signal) {
        val compact = DoubleArray(size - firstValid) { line[firstValid + it] }
        val e = ema(compact, compact.size, signal)
        for (i in e.indices) sig[firstValid + i] = e[i]
    }
    val hist = DoubleArray(size) { i -> if (line.at(i).isNaN() || sig.at(i).isNaN()) Double.NaN else line.at(i) - sig.at(i) }
    return Triple(line, sig, hist)
}

/**
 * Draw one pane at [top], [height] px tall, using the price pane's x-axis. In a
 * [box] on the chart it is the same study on the same axis, cut to the candles
 * the box covers and scaled to them.
 */
fun DrawScope.drawSubChart(model: ChartModel, sub: SubChart, top: Float, height: Float, paint: Paint, box: Rect? = null) {
    val st = model.state
    val s = model.series
    if (s.size == 0 || height < 20f) return
    val from = max(0, if (box == null) st.firstIndex - 1 else max(st.firstIndex, floor(st.indexOf(box.left)).toInt()) - 1)
    val to = if (box == null) st.lastIndex else min(st.lastIndex, ceil(st.indexOf(box.right)).toInt())
    val labelX = if (box == null) 6f else box.left + 6f + boxDotsPx
    val name = model.nameOf(sub)
    if (to <= from) { if (box != null) label(name, labelX, top, paint); return }

    if (box == null) drawLine(PaneGrid, Offset(0f, top), Offset(st.plotWidth, top), 1f)
    // A pane leaves its name out while it has nothing to show. A box keeps it: it is how it is moved.
    fun nameOnly() { if (box != null) label(name, labelX, top, paint) }

    when (sub.kind) {
        SubChart.VOLUME -> {
            // Scale to a high that one spike cannot set. Against the visible
            // maximum, a single session-close bar many times the others
            // flattens every normal bar to a line and the pane says nothing —
            // and it changes every time you pan, because the maximum does.
            // The 90th percentile is steady as you scroll; the few bars above
            // it are drawn at full height rather than dropped.
            val window = ArrayList<Double>(to - from + 1)
            for (i in from..to) window.add(s.volumes[i])
            if (window.isEmpty()) return nameOnly()
            window.sort()
            val peak = window[((window.size - 1) * 9) / 10].takeIf { it > 0.0 }
                ?: window.last().takeIf { it > 0.0 } ?: return nameOnly()
            val bw = max(1f, (st.barWidthPx * 0.7).toFloat())
            for (i in from..to) {
                val h = (s.volumes[i] / peak).coerceAtMost(1.0).toFloat() * (height - 6f)
                val x = st.xOf(i.toDouble() + 0.5)
                if (x < 0 || x > st.plotWidth) continue
                val up = s.closes[i] >= s.opens[i]
                drawRect((if (up) UpBar else DownBar).copy(alpha = 0.55f), Offset(x - bw / 2, top + height - h), Size(bw, h))
            }
            label(name, labelX, top, paint)
        }
        SubChart.RSI -> {
            val v = model.cache.ready("rsi:${sub.period}", s.version) ?: return nameOnly()
            fun y(value: Double) = top + height - (value.coerceIn(0.0, 100.0) / 100.0 * height).toFloat()
            for (level in listOf(30.0, 70.0)) {
                drawLine(PaneGrid, Offset(0f, y(level)), Offset(st.plotWidth, y(level)), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 6f)))
            }
            paneLine(st, from, to, RsiColor, 1.6f) { i -> v.at(i).takeIf { !it.isNaN() }?.let { y(it) } }
            val last = v.getOrNull(to)?.takeIf { !it.isNaN() }
            label(name + (last?.let { String.format(Locale.UK, "  %.0f", it) } ?: ""), labelX, top, paint)
        }
        SubChart.MACD -> {
            val (line, sig, hist) = model.cache.readyTriple(StudyValues.macd(model.studyValues).id, s.version) ?: return nameOnly()
            var span = 0.0
            for (i in from..to) {
                if (!line.at(i).isNaN()) span = max(span, abs(line.at(i)))
                if (!sig.at(i).isNaN()) span = max(span, abs(sig.at(i)))
            }
            if (span <= 0) return nameOnly()
            val mid = top + height / 2
            fun y(value: Double) = (mid - value / span * (height / 2 - 4f)).toFloat()
            drawLine(PaneGrid, Offset(0f, mid), Offset(st.plotWidth, mid), 1f)
            val bw = max(1f, (st.barWidthPx * 0.6).toFloat())
            for (i in from..to) {
                val h = hist.at(i)
                if (h.isNaN()) continue
                val x = st.xOf(i.toDouble() + 0.5)
                if (x < 0 || x > st.plotWidth) continue
                val yy = y(h)
                drawRect((if (h >= 0) UpBar else DownBar).copy(alpha = 0.45f), Offset(x - bw / 2, minOf(yy, mid)), Size(bw, abs(yy - mid)))
            }
            paneLine(st, from, to, MacdColor, 1.6f) { i -> line.at(i).takeIf { !it.isNaN() }?.let { y(it) } }
            paneLine(st, from, to, SignalColor, 1.4f) { i -> sig.at(i).takeIf { !it.isNaN() }?.let { y(it) } }
            label(name, labelX, top, paint)
        }
        else -> {
            val study = model.rustStudies.firstOrNull { it.key == sub.kind && it.pane == "sub" }
            if (study == null) { label(name + if (sub.kind in model.failedStudies) ", could not be drawn" else "", labelX, top, paint); return }
            drawStudyPane(st, study, if (sub.kind == SubChart.ATR) " ${sub.period}" else StudyValues.suffix(sub.kind, model.studyCatalogue, model.studyValues), from, to, top, height, labelX, paint)
        }
    }
}

private fun DrawScope.drawStudyPane(st: ChartState, study: com.golddesk.mobile.data.StudyOutputDto, lengths: String, from: Int, to: Int, top: Float, height: Float, labelX: Float, paint: Paint) {
    val name = StudyDrawing.paneName(study, lengths)
    val scale = StudyDrawing.scale(study, from, to)
    if (scale == null) { label(if (study.volume) "$name: none from this market" else "$name: needs more candles", labelX, top, paint); return }
    val (lo, hi) = scale.start to scale.endInclusive
    fun y(v: Double) = top + height - 4f - ((v.coerceIn(lo, hi) - lo) / (hi - lo)).toFloat() * (height - 8f)
    for (level in study.levels) if (level in scale)
        drawLine(PaneGrid, Offset(0f, y(level)), Offset(st.plotWidth, y(level)), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 6f)))
    study.lines.forEachIndexed { n, line ->
        fun at(i: Int) = line.values.getOrNull(i)?.takeIf { it.isFinite() }
        val role = study.roles.getOrNull(n) ?: "main"
        if (role == "histogram") {
            val bw = max(1f, (st.barWidthPx * 0.6).toFloat())
            val zero = y(0.0)
            for (i in from..to) {
                val v = at(i) ?: continue
                val x = st.xOf(i.toDouble() + 0.5)
                if (x < 0 || x > st.plotWidth) continue
                drawRect((if (v >= 0) UpBar else DownBar).copy(alpha = 0.6f), Offset(x - bw / 2, minOf(y(v), zero)), Size(bw, abs(y(v) - zero)))
            }
        } else {
            val color = when (role) { "upper" -> UpBar; "lower" -> DownBar; "signal" -> SignalColor; else -> MacdColor }
            paneLine(st, from, to, color, if (role == "main") 1.6f else 1.2f) { i -> at(i)?.let { y(it) } }
        }
    }
    val last = study.lines.firstOrNull()?.values?.getOrNull(to)?.takeIf { it.isFinite() }
    label(name + (last?.let { "  " + StudyDrawing.value(it) } ?: ""), labelX, top, paint)
}

private fun DrawScope.paneLine(st: ChartState, from: Int, to: Int, color: Color, stroke: Float, y: (Int) -> Float?) {
    val path = androidx.compose.ui.graphics.Path()
    var started = false
    var any = false
    for (i in from..to) {
        val yy = y(i)
        if (yy == null) { started = false; continue }
        val x = st.xOf(i.toDouble() + 0.5)
        if (!started) { path.moveTo(x, yy); started = true } else path.lineTo(x, yy)
        any = true
    }
    if (any) drawPath(path, color, style = Stroke(stroke))
}

private fun DrawScope.label(text: String, x: Float, top: Float, paint: Paint) {
    // The axis is written with the same paint: left white, its labels were lost on a light chart.
    val ink = paint.color
    paint.color = com.golddesk.mobile.ui.Palette.axisText.toArgb()
    drawContext.canvas.nativeCanvas.drawText(text, x, top + paint.textSize + 2f, paint)
    paint.color = ink
}
