package com.golddesk.mobile.chart

/**
 * Stacked charts share one moment in time. Holding a crosshair on one pane
 * marks the same instant on every other pane, whatever its market or
 * timeframe, so "what was gold doing on this bitcoin candle" is one look
 * instead of two axes read by eye.
 */
object CrosshairLink {
    /**
     * The bar that contains unix second [t]: the last bar opening at or before
     * it, provided [t] falls inside that bar's [tfSeconds]. Null when [t] is
     * before the first bar or after the last one closes -- the pane has no bar
     * there (a market that was shut), and saying so beats pointing at the wrong one.
     */
    fun barIndexAt(times: LongArray, size: Int, tfSeconds: Long, t: Long): Int? {
        if (size <= 0 || t < times[0]) return null
        var lo = 0
        var hi = size - 1
        while (lo < hi) {
            val mid = (lo + hi + 1) ushr 1
            if (times[mid] <= t) lo = mid else hi = mid - 1
        }
        return lo.takeIf { t < times[lo] + tfSeconds.coerceAtLeast(1) }
    }

    /** The open time of the bar under screen x, or null off the series. */
    fun timeAt(model: ChartModel, x: Float): Long? {
        val s = model.series
        val i = model.state.indexOf(x).toInt()
        return if (i in 0 until s.size) s.times[i] else null
    }
}
