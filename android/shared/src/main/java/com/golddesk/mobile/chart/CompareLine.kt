package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar

/**
 * A second market laid over the chart: both start level at the left edge of
 * what is on screen, so the gap between them is how much further one has moved.
 */
class CompareOverlay(val symbol: String, bars: List<CoreBar>) {
    private val times = LongArray(bars.size) { bars[it].time }
    private val closes = DoubleArray(bars.size) { bars[it].close }

    /** The other market's last close at or before unix second [t]; a later price is never read. */
    private fun closeAt(t: Long): Double {
        val i = times.binarySearch(t).let { if (it >= 0) it else -it - 2 }
        return if (i >= 0) closes[i] else Double.NaN
    }

    /** [values] in the chart's own prices for bars [first] on, NaN where the other market has none, and its move in percent. */
    class Line(val first: Int, val values: DoubleArray, val percent: Double)

    fun line(series: BarSeries, from: Int, to: Int): Line? {
        if (from < 0 || to >= series.size || from > to) return null
        val other = DoubleArray(to - from + 1) { closeAt(series.times[from + it]) }
        val start = other.indexOfFirst { !it.isNaN() }
        if (start < 0 || other[start] <= 0 || series.closes[from + start] <= 0) return null
        val scale = series.closes[from + start] / other[start]
        return Line(from, DoubleArray(other.size) { other[it] * scale }, (other.last() / other[start] - 1) * 100)
    }
}
