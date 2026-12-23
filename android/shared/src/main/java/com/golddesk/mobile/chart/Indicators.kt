package com.golddesk.mobile.chart

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import kotlin.math.max
import kotlin.math.sqrt

/**
 * Price overlays you add yourself: moving averages and Bollinger bands,
 * computed on the loaded closes. They are per chart (symbol + timeframe is
 * irrelevant — a 21 EMA is a 21 EMA), stored in prefs as "ema:21,sma:200,bb:20".
 */
data class Indicator(val kind: String, val period: Int) {
    val id: String get() = "$kind:$period"
    val label: String get() = when (kind) {
        BB -> "Bollinger $period"
        VWAP -> if (period >= 7) "VWAP week" else "VWAP day"
        else -> "${kind.uppercase()} $period"
    }

    /** Colour is derived from the period so two EMAs never collide. */
    val color: Color get() = when (kind) {
        BB -> Color(0xFF7FA8D9)
        VWAP -> if (period >= 7) Color(0xFFB07CE8) else Color(0xFF52C9C0)
        else -> PALETTE[period % PALETTE.size]
    }

    companion object {
        const val EMA = "ema"
        const val SMA = "sma"
        const val BB = "bb"
        /** Period 1: from each broker midnight; 7: from each broker Monday. */
        const val VWAP = "vwap"

        private val PALETTE = listOf(
            Color(0xFFE0A106), Color(0xFF4DA3FF), Color(0xFFB07CE8),
            Color(0xFF52C9C0), Color(0xFFE07A5F), Color(0xFF9BB33A),
            Color(0xFFD9A441),
        )

        /** What the Indicators menu offers. */
        val PRESETS = listOf(
            Indicator(EMA, 9), Indicator(EMA, 21), Indicator(EMA, 50), Indicator(EMA, 200),
            Indicator(SMA, 50), Indicator(SMA, 200),
            Indicator(BB, 20),
            Indicator(VWAP, 1), Indicator(VWAP, 7),
        )

        private val KINDS = setOf(EMA, SMA, BB, VWAP)

        /** Anything not recognised is dropped: a stored string is user data. */
        fun parse(s: String): List<Indicator> = s.split(',').mapNotNull { spec ->
            val (k, p) = spec.trim().split(':').takeIf { it.size == 2 } ?: return@mapNotNull null
            if (k !in KINDS) return@mapNotNull null
            p.toIntOrNull()?.takeIf { if (k == VWAP) it == 1 || it == 7 else it in 2..500 }?.let { Indicator(k, it) }
        }

        fun serialise(list: List<Indicator>): String = list.joinToString(",") { it.id }
    }
}

/** Exponential moving average; index 0..period-2 are NaN (not enough history). */
fun ema(values: DoubleArray, size: Int, period: Int): DoubleArray {
    val out = DoubleArray(size) { Double.NaN }
    if (size < period) return out
    val k = 2.0 / (period + 1)
    var sum = 0.0
    for (i in 0 until period) sum += values[i]
    out[period - 1] = sum / period
    for (i in period until size) out[i] = values[i] * k + out[i - 1] * (1 - k)
    return out
}

fun sma(values: DoubleArray, size: Int, period: Int): DoubleArray {
    val out = DoubleArray(size) { Double.NaN }
    if (size < period) return out
    var sum = 0.0
    for (i in 0 until size) {
        sum += values[i]
        if (i >= period) sum -= values[i - period]
        if (i >= period - 1) out[i] = sum / period
    }
    return out
}

/** Standard deviation over the same window, for the bands. */
private fun stdev(values: DoubleArray, size: Int, period: Int, mean: DoubleArray): DoubleArray {
    val out = DoubleArray(size) { Double.NaN }
    for (i in period - 1 until size) {
        var acc = 0.0
        for (j in i - period + 1..i) { val d = values[j] - mean[i]; acc += d * d }
        out[i] = sqrt(acc / period)
    }
    return out
}

/** Draw every configured indicator over the candles. */
fun DrawScope.drawIndicators(model: ChartModel) {
    val s = model.series
    if (s.size == 0 || model.indicators.isEmpty()) return
    val st = model.state
    val from = max(0, st.firstIndex - 1)
    val to = st.lastIndex
    if (to <= from) return

    for (ind in model.indicators) {
        if (model.isHidden(ChartHidden.of(ind))) continue
        val colour = model.colorOf(ind)
        when (ind.kind) {
            Indicator.VWAP -> {
                val mid = model.cache.ready("vwap-mid:${ind.period}", s.version) ?: continue
                val sd = model.cache.ready("vwap-sd:${ind.period}", s.version) ?: continue
                for (k in model.studies.vwap.bands.multiples()) {
                    polyline(st, from, to) { i -> mid.at(i) + k * sd.at(i) }
                        ?.let { drawPath(it, colour.copy(alpha = if (kotlin.math.abs(k) > 1.5) 0.3f else 0.45f), style = Stroke(1f)) }
                }
                polyline(st, from, to) { i -> mid.at(i) }?.let { drawPath(it, colour, style = Stroke(model.widthOf(ind, 1.8f))) }
            }
            Indicator.BB -> {
                val mid = model.cache.ready("bb-mid:${ind.period}", s.version) ?: continue
                val sd = model.cache.ready("bb-sd:${ind.period}", s.version) ?: continue
                val wide = StudyValues.deviations(model.studyValues)
                polyline(st, from, to) { i -> mid.at(i) + wide * sd.at(i) }?.let { drawPath(it, colour.copy(alpha = 0.55f), style = Stroke(model.widthOf(ind, 1.2f))) }
                polyline(st, from, to) { i -> mid.at(i) - wide * sd.at(i) }?.let { drawPath(it, colour.copy(alpha = 0.55f), style = Stroke(model.widthOf(ind, 1.2f))) }
                polyline(st, from, to) { i -> mid.at(i) }?.let { drawPath(it, colour.copy(alpha = 0.35f), style = Stroke(1f)) }
            }
            else -> {
                val v = model.cache.ready(ind.id, s.version) ?: continue
                polyline(st, from, to) { i -> v.at(i) }?.let { drawPath(it, colour, style = Stroke(model.widthOf(ind, 1.6f))) }
            }
        }
    }
}

/** The deviations the bands are drawn at: none, ±1, or ±2 and ±1, outermost first. */
fun BandMode.multiples(): List<Double> = when (this) {
    BandMode.OFF -> emptyList()
    BandMode.ONE -> listOf(1.0, -1.0)
    BandMode.TWO -> listOf(2.0, 1.0, -1.0, -2.0)
}

/** Build a path across the visible range, breaking where the value is NaN. */
internal fun polyline(st: ChartState, from: Int, to: Int, value: (Int) -> Double): Path? {
    val path = Path()
    var started = false
    var any = false
    for (i in from..to) {
        val v = value(i)
        if (v.isNaN()) { started = false; continue }
        val x = st.xOf(i.toDouble() + 0.5)
        val y = st.yOf(v)
        if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
        any = true
    }
    return if (any) path else null
}

/** Legend text for the top-left of the chart, e.g. "EMA 21 · EMA 50". */
fun indicatorLegend(model: ChartModel): List<Pair<String, Color>> =
    model.indicators.map { StudyValues.name(it, model.studyValues) to model.colorOf(it) }

/**
 * VWAP from each broker day ([week] false) or Monday, and its volume-weighted
 * standard deviation, as gd-core rules/flow.rs `vwap` computes it for the
 * strategies: typical price (high + low + close) / 3 weighted by tick volume.
 * NaN until the period has volume.
 */
fun vwapBands(times: LongArray, highs: DoubleArray, lows: DoubleArray, closes: DoubleArray, volumes: DoubleArray,
              size: Int, week: Boolean, offsetNow: Long): Pair<DoubleArray, DoubleArray> {
    val mid = DoubleArray(size) { Double.NaN }
    val sd = DoubleArray(size) { Double.NaN }
    var period = Long.MIN_VALUE; var v = 0.0; var pv = 0.0; var pv2 = 0.0
    for (i in 0 until size) {
        val local = times[i] + Timeframes.serverOffsetAt(times[i], offsetNow)
        val day = Math.floorDiv(local, 86_400L)
        // 1970-01-01 was a Thursday: +3 starts weeks on Monday.
        val p = if (week) Math.floorDiv(day + 3, 7L) else day
        if (p != period) { period = p; v = 0.0; pv = 0.0; pv2 = 0.0 }
        val typical = (highs[i] + lows[i] + closes[i]) / 3
        val w = max(volumes[i], 0.0)
        v += w; pv += typical * w; pv2 += typical * typical * w
        if (v > 0) { val m = pv / v; mid[i] = m; sd[i] = sqrt(max(pv2 / v - m * m, 0.0)) }
    }
    return mid to sd
}
