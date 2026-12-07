package com.golddesk.mobile.orderflow

/** Pure arithmetic for the depth ladder's size bars. No Android types. */
object LadderMath {
    /** Bar fractions per row, 0..1, for the bid and the ask side. Same lengths as the input arrays. */
    class Bars(val bid: DoubleArray, val ask: DoubleArray)

    /**
     * Bar fractions for the rows [first]..[last] (inclusive, clamped to the ladder). Both sides are
     * scaled by the largest bid or ask size among those rows, so the bars compare with each other.
     * Rows outside the range, and zero or negative sizes, give 0. Never NaN.
     */
    fun bars(bid: LongArray, ask: LongArray, first: Int, last: Int): Bars {
        val outBid = DoubleArray(bid.size)
        val outAsk = DoubleArray(ask.size)
        val lo = maxOf(0, first)
        val hi = minOf(minOf(bid.size, ask.size) - 1, last)
        if (lo > hi) return Bars(outBid, outAsk)
        var largest = 0L
        for (i in lo..hi) largest = maxOf(largest, bid[i], ask[i])
        if (largest <= 0L) return Bars(outBid, outAsk)
        val scale = largest.toDouble()
        for (i in lo..hi) {
            outBid[i] = fraction(bid[i], scale)
            outAsk[i] = fraction(ask[i], scale)
        }
        return Bars(outBid, outAsk)
    }

    /** One size as a fraction of [scale]: 0 for an empty size or a broken scale, never above 1. */
    fun fraction(size: Long, scale: Double): Double {
        if (size <= 0L || !(scale > 0.0)) return 0.0
        return (size / scale).coerceIn(0.0, 1.0)
    }
}
