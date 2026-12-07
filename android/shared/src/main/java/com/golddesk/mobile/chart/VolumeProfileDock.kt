package com.golddesk.mobile.chart

/**
 * Where volume sits on the chart, matching top charting platforms:
 *   - BOTTOM: classic vertical volume histogram along the bottom edge
 *   - LEFT: horizontal Volume Profile (VPVR) docked on the left edge with POC & Value Area
 *   - RIGHT: horizontal Volume Profile (VPVR) docked on the right edge (beside the price axis)
 *   - OFF: hidden
 */
enum class VolumePlacement(val label: String) {
    BOTTOM("Bottom"),
    LEFT("Left profile"),
    RIGHT("Right profile"),
    OFF("Off"),
}

data class VolumeBucket(
    val priceLow: Double,
    val priceHigh: Double,
    val total: Double,
) {
    val mid: Double get() = (priceLow + priceHigh) * 0.5
}

data class VolumeProfile(
    val buckets: List<VolumeBucket>,
    val pocPrice: Double,
    val valueAreaLow: Double,
    val valueAreaHigh: Double,
    val maxBucketVolume: Double,
)

/** Pure Visible-Range Volume Profile (VPVR) calculator with POC and 70% Value Area. */
object VolumeProfileMath {
    fun compute(
        opens: DoubleArray,
        highs: DoubleArray,
        lows: DoubleArray,
        closes: DoubleArray,
        volumes: DoubleArray,
        fromIndex: Int,
        toIndex: Int,
        bins: Int = 28,
    ): VolumeProfile? {
        if (opens.isEmpty() || fromIndex > toIndex) return null
        val start = fromIndex.coerceIn(0, opens.lastIndex)
        val end = toIndex.coerceIn(start, opens.lastIndex)
        var lo = Double.POSITIVE_INFINITY
        var hi = Double.NEGATIVE_INFINITY
        for (i in start..end) {
            if (lows[i] < lo) lo = lows[i]
            if (highs[i] > hi) hi = highs[i]
        }
        val span = hi - lo
        if (!span.isFinite() || span <= 1e-9) return null
        val nBins = bins.coerceIn(8, 64)
        val step = span / nBins
        val totals = DoubleArray(nBins)

        for (i in start..end) {
            val vol = volumes.getOrElse(i) { 0.0 }
            val bLo = ((lows[i] - lo) / step).toInt().coerceIn(0, nBins - 1)
            val bHi = ((highs[i] - lo) / step).toInt().coerceIn(bLo, nBins - 1)
            val share = vol / (bHi - bLo + 1)
            for (b in bLo..bHi) totals[b] += share
        }

        val buckets = (0 until nBins).map { b ->
            VolumeBucket(lo + b * step, lo + (b + 1) * step, totals[b])
        }
        var pocIdx = 0
        var maxV = 0.0
        var totalV = 0.0
        for (i in buckets.indices) {
            val t = buckets[i].total
            totalV += t
            if (t > maxV) {
                maxV = t
                pocIdx = i
            }
        }
        if (maxV <= 0.0) return null

        // Expand outward from POC until 70% of total visible volume is covered (Value Area)
        val targetV = totalV * 0.70
        var accV = buckets[pocIdx].total
        var vaLo = pocIdx
        var vaHi = pocIdx
        while (accV < targetV && (vaLo > 0 || vaHi < nBins - 1)) {
            val downV = if (vaLo > 0) buckets[vaLo - 1].total else -1.0
            val upV = if (vaHi < nBins - 1) buckets[vaHi + 1].total else -1.0
            if (upV >= downV && vaHi < nBins - 1) {
                vaHi++
                accV += buckets[vaHi].total
            } else if (vaLo > 0) {
                vaLo--
                accV += buckets[vaLo].total
            } else {
                break
            }
        }

        return VolumeProfile(
            buckets = buckets,
            pocPrice = buckets[pocIdx].mid,
            valueAreaLow = buckets[vaLo].priceLow,
            valueAreaHigh = buckets[vaHi].priceHigh,
            maxBucketVolume = maxV,
        )
    }
}
