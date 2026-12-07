package com.golddesk.mobile.widget

import kotlinx.serialization.Serializable
import kotlin.math.max
import kotlin.math.min

/** One candle as the widgets keep it: time in seconds, open, high, low, close. */
@Serializable
data class WidgetBar(val t: Long = 0, val o: Double = 0.0, val h: Double = 0.0, val l: Double = 0.0, val c: Double = 0.0) {
    val valid: Boolean get() = listOf(o, h, l, c).all { it.isFinite() && it > 0 } && h >= l
}

/** A point in bitmap pixels. */
data class Pt(val x: Float, val y: Float)

/** The prices a chart spans, low to high. */
data class PriceRange(val min: Double, val max: Double) {
    val span: Double get() = max - min
}

/** One candle in bitmap pixels; y grows downwards, so the high has the smallest y. */
data class CandleShape(
    val x: Float,
    val half: Float,
    val openY: Float,
    val closeY: Float,
    val highY: Float,
    val lowY: Float,
    val up: Boolean,
) {
    val bodyTop: Float get() = min(openY, closeY)
    /** At least one pixel tall, so a doji still shows. */
    val bodyBottom: Float get() = max(max(openY, closeY), bodyTop + 1f)
}

/** The drawing area inside a bitmap: what is left after the margins and the price-label gutter. */
data class Plot(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width: Float get() = right - left
    val height: Float get() = bottom - top
}

/**
 * The geometry of the widget charts, in plain numbers so it can be tested without a
 * Bitmap. The renderer only draws what these functions place.
 */
object ChartGeometry {
    /**
     * The span of [values] and [extra] (entry lines, the last price), padded by [pad] of the
     * span at each end. Null when nothing is drawable. A flat series gets a small span so it
     * draws as a level line in the middle.
     */
    fun range(values: List<Double>, extra: List<Double> = emptyList(), pad: Double = 0.06): PriceRange? {
        val all = (values + extra).filter { it.isFinite() && it > 0 }
        if (all.isEmpty()) return null
        var lo = all.min()
        var hi = all.max()
        if (hi - lo <= hi * 1e-9) {
            val half = max(hi * 0.001, 1e-6)
            lo -= half
            hi += half
        }
        val p = (hi - lo) * pad
        return PriceRange(lo - p, hi + p)
    }

    /** The range of [bars] (highs and lows) with [extra] prices included. */
    @JvmName("rangeOfBars")
    fun range(bars: List<WidgetBar>, extra: List<Double>, pad: Double = 0.06): PriceRange? =
        range(bars.filter { it.valid }.flatMap { listOf(it.h, it.l) }, extra, pad)

    /** The y pixel of [price] in [plot]: the top of the plot is the top of the range. */
    fun y(price: Double, range: PriceRange, plot: Plot): Float {
        val share = if (range.span > 0) (price - range.min) / range.span else 0.5
        return (plot.bottom - share * plot.height).toFloat()
    }

    /** Whether [price] falls inside [range], so a line at it can be drawn. */
    fun inside(price: Double, range: PriceRange): Boolean = price.isFinite() && price >= range.min && price <= range.max

    /**
     * The points of a line through [closes], evenly spaced from the left of [plot] to its
     * right. One close gives a flat line across the plot; none gives nothing.
     */
    fun line(closes: List<Double>, plot: Plot, range: PriceRange? = range(closes, pad = 0.08)): List<Pt> {
        val values = closes.filter { it.isFinite() && it > 0 }
        if (values.isEmpty() || range == null) return emptyList()
        if (values.size == 1) {
            val y = y(values[0], range, plot)
            return listOf(Pt(plot.left, y), Pt(plot.right, y))
        }
        val step = plot.width / (values.size - 1)
        return values.mapIndexed { i, v -> Pt(plot.left + step * i, y(v, range, plot)) }
    }

    /**
     * The candles of [bars], each in an equal slot across [plot], bodies 70% of the slot
     * (at least one pixel either side of the centre).
     */
    fun candles(bars: List<WidgetBar>, plot: Plot, range: PriceRange): List<CandleShape> {
        val shown = bars.filter { it.valid }
        if (shown.isEmpty()) return emptyList()
        val slot = plot.width / shown.size
        val half = max(1f, slot * 0.35f)
        return shown.mapIndexed { i, b ->
            CandleShape(
                x = plot.left + slot * (i + 0.5f),
                half = half,
                openY = y(b.o, range, plot),
                closeY = y(b.c, range, plot),
                highY = y(b.h, range, plot),
                lowY = y(b.l, range, plot),
                up = b.c >= b.o,
            )
        }
    }

    /**
     * The bitmap size for a widget area of [widthDp] x [heightDp] at [density], no wider than
     * [maxWidthPx] (a home screen refuses very large bitmaps), keeping the shape.
     */
    fun bitmapSize(widthDp: Float, heightDp: Float, density: Float, maxWidthPx: Int = 800): Pair<Int, Int> {
        val w = max(1f, widthDp * density)
        val h = max(1f, heightDp * density)
        val scale = if (w > maxWidthPx) maxWidthPx / w else 1f
        return Pair(max(1, (w * scale).toInt()), max(1, (h * scale).toInt()))
    }

    /** Label y positions for [ys] (pixels), pushed apart to at least [gap] so labels never overlap; order kept. */
    fun spreadLabels(ys: List<Float>, gap: Float, top: Float, bottom: Float): List<Float> {
        if (ys.isEmpty()) return emptyList()
        val order = ys.indices.sortedBy { ys[it] }
        val out = FloatArray(ys.size)
        var last = Float.NEGATIVE_INFINITY
        for (i in order) {
            val y = max(ys[i], last + gap).coerceAtLeast(top)
            out[i] = y
            last = y
        }
        // Anything pushed past the bottom is pulled back up, keeping the gaps.
        var limit = bottom
        for (i in order.reversed()) {
            if (out[i] > limit) out[i] = limit
            limit = out[i] - gap
        }
        return out.toList()
    }

    /** The day's high and low from [bars], or null without bars. */
    fun highLow(bars: List<WidgetBar>): Pair<Double, Double>? {
        val v = bars.filter { it.valid }
        if (v.isEmpty()) return null
        return Pair(v.maxOf { it.h }, v.minOf { it.l })
    }
}
