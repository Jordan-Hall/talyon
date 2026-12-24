package com.golddesk.mobile.chart

import android.graphics.Paint
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import com.golddesk.mobile.data.PeriodLevel
import kotlin.math.max

/**
 * "OLTG Previous Candle Levels", the One-Legged Trader Group's TradingView
 * study, as far as its page shows it: the previous day, week and month high and
 * low (and the middle of the day and month), an Asia and a London opening
 * range, the 50, 100 and 200 averages, a VWAP and fair value gaps, each with
 * the colours and switches the page lists.
 *
 * The levels are the previous calendar periods from the engine, never the
 * running one, whatever the original does with the period still forming.
 */
object OltgLevels {
    /** The study's lines, labelled as its page labels them ("Daily High", "Weekly Low", "Monthly 50%"). The weekly period has no middle. */
    fun lines(periods: List<PeriodLevel>, o: OltgSettings): List<DrawnLevel> {
        val out = ArrayList<DrawnLevel>()
        fun add(name: String, price: Double, colour: Long, mid: Boolean) {
            out += DrawnLevel(if (o.showLabels) name else "", price, Color(colour), if (mid) LineStyle.DASHED else LineStyle.SOLID, if (mid) 1f else 1.6f, taken = false)
        }
        for (p in periods) {
            if (p.current) continue
            if (!(p.high.isFinite() && p.low.isFinite() && p.high > 0 && p.low > 0)) continue
            when (p.period) {
                "day" -> { add("Daily High", p.high, o.dailyHigh, false); add("Daily Low", p.low, o.dailyLow, false); add("Daily 50%", p.mid, o.dailyMid, true) }
                "week" -> { add("Weekly High", p.high, o.weeklyHigh, false); add("Weekly Low", p.low, o.weeklyLow, false) }
                "month" -> { add("Monthly High", p.high, o.monthlyHigh, false); add("Monthly Low", p.low, o.monthlyLow, false); add("Monthly 50%", p.mid, o.monthlyMid, true) }
            }
        }
        return out
    }
}

/** A fair value gap as the study draws it: candles [from] to [to] inclusive. */
data class OltgGap(val bullish: Boolean, val lo: Double, val hi: Double, val from: Int, val to: Int)

object OltgFvg {
    /**
     * Three-candle gaps: the third candle's low above the first's high (bullish) or
     * its high below the first's low (bearish). A box starts at the middle candle
     * and lasts [OltgSettings.fvgLength] candles. With removal on, a gap whose
     * candle closes beyond it while the box is alive is dropped altogether. Only the newest
     * [OltgSettings.fvgMax] are kept.
     */
    fun gaps(highs: DoubleArray, lows: DoubleArray, closes: DoubleArray, size: Int, o: OltgSettings): List<OltgGap> {
        if (!o.showFvg) return emptyList()
        val out = ArrayList<OltgGap>()
        for (i in 2 until size) {
            val bull = lows[i] > highs[i - 2]
            val bear = highs[i] < lows[i - 2]
            if ((bull && !o.showBullFvg) || (bear && !o.showBearFvg) || !(bull || bear)) continue
            val lo = if (bull) highs[i - 2] else highs[i]
            val hi = if (bull) lows[i] else lows[i - 2]
            val from = i - 1
            val last = minOf(size - 1, from + o.fvgLength)
            var removed = false
            if (o.fvgRemoveOnClose) for (j in i + 1..last) {
                if ((bull && closes[j] < lo) || (!bull && closes[j] > hi)) { removed = true; break }
            }
            if (!removed) out += OltgGap(bull, lo, hi, from, last)
        }
        return if (out.size > o.fvgMax) out.subList(out.size - o.fvgMax, out.size) else out
    }
}

/** Draws the OLTG study: gaps, opening ranges, averages, VWAP, then the previous-period levels on top. */
fun DrawScope.drawOltg(model: ChartModel, paint: Paint) {
    val o = model.studies.oltg
    if (!model.oltgShown) return
    val s = model.series
    val st = model.state
    if (s.size > 0) {
        if (o.showFvg) {
            val alpha = (((100 - o.fvgTransparency) / 100f) * 0.72f).coerceIn(0.05f, 0.35f)
            val placedLabelYs = ArrayList<Float>()
            val savedSize = paint.textSize
            paint.textSize = savedSize * 0.82f
            for (g in OltgFvg.gaps(s.highs, s.lows, s.closes, s.size, o)) {
                if (g.to < st.firstIndex - 1 || g.from > st.lastIndex) continue
                val x0 = st.xOf(g.from.toDouble()).coerceAtLeast(0f)
                val x1 = st.xOf(g.to.toDouble() + 1.0).coerceAtMost(st.plotWidth)
                if (x1 <= x0) continue
                val top = st.yOf(g.hi); val bottom = st.yOf(g.lo)
                val boxH = (bottom - top).coerceAtLeast(1f)
                val fill = Color(if (g.bullish) o.bullFvgColour else o.bearFvgColour)
                drawRect(fill.copy(alpha = alpha), Offset(x0, top), Size(x1 - x0, boxH))
                // Crisp subtle top/bottom edges instead of muddy solid slabs.
                drawLine(fill.copy(alpha = 0.42f), Offset(x0, top), Offset(x1, top), 1f)
                drawLine(fill.copy(alpha = 0.42f), Offset(x0, bottom), Offset(x1, bottom), 1f)
                if (o.fvgMid) {
                    val y = st.yOf((g.hi + g.lo) / 2)
                    drawLine(Color(if (g.bullish) o.bullMidColour else o.bearMidColour).copy(alpha = 0.55f), Offset(x0, y), Offset(x1, y), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 4f)))
                }
                if (o.fvgText && x1 - x0 > 38f && boxH > 8f) {
                    val label = if (g.bullish) "Bull FVG" else "Bear FVG"
                    val tw = paint.measureText(label)
                    val ph = paint.textSize + 6f
                    val centerY = (top + bottom) * 0.5f
                    if (placedLabelYs.none { kotlin.math.abs(it - centerY) < ph + 4f }) {
                        placedLabelYs += centerY
                        val pillX = (x1 - tw - 12f).coerceAtLeast(x0 + 2f)
                        val pillY = centerY - ph * 0.5f
                        drawRoundRect(
                            color = Color(0xCC0D1117),
                            topLeft = Offset(pillX, pillY),
                            size = Size(tw + 10f, ph),
                            cornerRadius = androidx.compose.ui.geometry.CornerRadius(6f, 6f),
                        )
                        paint.color = fill.copy(alpha = 0.95f).toArgbInt()
                        drawContext.canvas.nativeCanvas.drawText(label, pillX + 5f, centerY + paint.textSize * 0.34f, paint)
                    }
                }
            }
            paint.textSize = savedSize
        }
        drawOrb(model, o.orbSpecs(), paint)
        val from = max(0, st.firstIndex - 1)
        val to = st.lastIndex
        if (to > from) {
            for ((on, period, colour, width) in listOf(
                Quad(o.showEma50, 50, o.ema50Colour, o.ema50Width), Quad(o.showEma100, 100, o.ema100Colour, o.ema100Width), Quad(o.showEma200, 200, o.ema200Colour, o.ema200Width),
            )) {
                if (!on) continue
                val v = model.cache.ready("ema:$period", s.version) ?: continue
                polyline(st, from, to) { i -> v.at(i) }?.let { drawPath(it, Color(colour), style = Stroke(width * 0.9f)) }
            }
            if (o.showVwap) model.cache.ready("vwap-mid:1", s.version)?.let { v ->
                polyline(st, from, to) { i -> v.at(i) }?.let { drawPath(it, Color(o.vwapColour), style = Stroke(o.vwapWidth * 0.9f)) }
            }
        }
    }
    val m = model.markup
    if (m != null && m.symbol == model.symbol && m.timeframe == model.timeframe) {
        drawLevels(model, OltgLevels.lines(m.periods, o), paint, o.labelSize.scale)
    }
}

private data class Quad(val on: Boolean, val period: Int, val colour: Long, val width: Int)

private fun Color.toArgbInt(): Int = android.graphics.Color.argb((alpha * 255).toInt(), (red * 255).toInt(), (green * 255).toInt(), (blue * 255).toInt())
