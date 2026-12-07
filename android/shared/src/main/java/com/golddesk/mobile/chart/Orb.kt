package com.golddesk.mobile.chart

import android.graphics.Paint
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import java.time.Instant
import java.time.LocalTime
import java.time.ZoneId

/** One opening range to draw: where it starts, how long, and what to show of it. */
data class OrbSpec(
    val name: String,
    val zone: String,
    val hour: Int,
    val minute: Int,
    val minutes: Int,
    val extendMinutes: Int,
    val showHigh: Boolean,
    val showLow: Boolean,
    val showMid: Boolean,
    val colour: Long,
)

/** A day's opening range: the highest high and lowest low of the candles that open inside it. */
data class OrbRange(val start: Long, val end: Long, val high: Double, val low: Double) {
    val mid: Double get() = (high + low) / 2.0
}

/**
 * The opening range: the high and low of the first minutes of a session, drawn
 * as a box with its lines running on for a while. The start is a clock time in
 * a named place, so it follows that place's daylight saving.
 *
 * Only candles that open inside the range count, so the chart's timeframe must
 * not be longer than the range: a 15 minute range needs M15 or shorter. A day
 * with no candle inside its range gets no box.
 */
object Orb {
    const val DEFAULT_COLOUR = 0xFF4DA3FF

    fun zoneOf(name: String): ZoneId? = runCatching { ZoneId.of(name.trim()) }.getOrNull()

    /** The longest candle, in seconds, that can still read a range of [minutes]. */
    fun longestTimeframe(minutes: Int): Long = minutes * 60L

    fun ranges(times: LongArray, highs: DoubleArray, lows: DoubleArray, size: Int, spec: OrbSpec): List<OrbRange> {
        val zone = zoneOf(spec.zone) ?: return emptyList()
        if (size == 0 || spec.minutes <= 0) return emptyList()
        val at = LocalTime.of(spec.hour.coerceIn(0, 23), spec.minute.coerceIn(0, 59))
        val length = spec.minutes * 60L
        val byStart = LinkedHashMap<Long, DoubleArray>()
        var lastDate: java.time.LocalDate? = null
        val starts = LongArray(2)
        for (i in 0 until size) {
            val t = times[i]
            val date = Instant.ofEpochSecond(t).atZone(zone).toLocalDate()
            // A range can run past midnight, so the day before may own this candle.
            if (date != lastDate) {
                lastDate = date
                starts[0] = date.minusDays(1).atTime(at).atZone(zone).toEpochSecond()
                starts[1] = date.atTime(at).atZone(zone).toEpochSecond()
            }
            for (s in starts) {
                if (t < s || t >= s + length) continue
                val r = byStart.getOrPut(s) { doubleArrayOf(Double.NEGATIVE_INFINITY, Double.POSITIVE_INFINITY) }
                if (highs[i] > r[0]) r[0] = highs[i]
                if (lows[i] < r[1]) r[1] = lows[i]
            }
        }
        return byStart.map { (s, r) -> OrbRange(s, s + length, r[0], r[1]) }
            .filter { it.high.isFinite() && it.low.isFinite() && it.high >= it.low }
    }
}

/** Opening ranges worked out once per series version and spec, not once a frame. */
class OrbMemo {
    private var series: BarSeries? = null
    private var version = -1
    private val map = HashMap<OrbSpec, List<OrbRange>>()

    fun ranges(s: BarSeries, spec: OrbSpec): List<OrbRange> {
        if (series !== s || version != s.version) { map.clear(); series = s; version = s.version }
        return map.getOrPut(spec) { Orb.ranges(s.times, s.highs, s.lows, s.size, spec) }
    }
}

/** Draws the opening ranges [specs] asks for: a box, high and low lines, a dashed middle, and a name at the left. */
fun DrawScope.drawOrb(model: ChartModel, specs: List<OrbSpec>, paint: Paint) {
    if (specs.isEmpty()) return
    val s = model.series
    if (s.size == 0) return
    val st = model.state
    val digits = model.spec.digits.coerceIn(0, 8)
    for (spec in specs) {
        val colour = Color(spec.colour)
        for (r in model.orbMemo.ranges(s, spec)) {
            val x0 = st.xOfTime(r.start)
            val x1 = st.xOfTime(r.end + spec.extendMinutes * 60L)
            if (x1 < 0f || x0 > st.plotWidth) continue
            val left = x0.coerceAtLeast(0f)
            val right = x1.coerceAtMost(st.plotWidth)
            if (right <= left) continue
            val yHi = st.yOf(r.high); val yLo = st.yOf(r.low)
            drawRect(colour.copy(alpha = 0.10f), Offset(left, yHi), Size(right - left, (yLo - yHi).coerceAtLeast(1f)))
            fun line(price: Double, y: Float, dashed: Boolean, tag: String) {
                drawLine(colour.copy(alpha = 0.9f), Offset(left, y), Offset(right, y), if (dashed) 1f else 1.4f,
                    pathEffect = if (dashed) PathEffect.dashPathEffect(floatArrayOf(6f, 6f)) else null)
                if (x0 >= 0f) {
                    paint.color = android.graphics.Color.argb(230, (colour.red * 255).toInt(), (colour.green * 255).toInt(), (colour.blue * 255).toInt())
                    drawContext.canvas.nativeCanvas.drawText("${spec.name} $tag ${"%.${digits}f".format(java.util.Locale.UK, price)}", left + 4f, y - 3f, paint)
                }
            }
            if (spec.showHigh) line(r.high, yHi, false, "high")
            if (spec.showLow) line(r.low, yLo, false, "low")
            if (spec.showMid) line(r.mid, st.yOf(r.mid), true, "mid")
        }
    }
}
