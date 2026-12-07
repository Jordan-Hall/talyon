package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlin.math.max
import kotlin.math.min

/**
 * Multi-Timeframe Higher-Timeframe (HTF) Overlays rendered directly on a lower
 * timeframe chart (e.g. H1 / H4 FVG zones, Order Blocks, and HTF EMA-50 on M5/M15).
 */
data class HtfZone(
    val tf: String,
    val kind: String, // "FVG" or "OB"
    val bullish: Boolean,
    val top: Double,
    val bottom: Double,
    val startTime: Long,
)

data class HtfOverlayData(
    val tf: String,
    val zones: List<HtfZone> = emptyList(),
    val ema50: List<Pair<Long, Double>> = emptyList(),
)

object HtfOverlayCalculator {
    /**
     * Detect unmitigated Fair Value Gaps, recent bullish/bearish Order Blocks,
     * and EMA(50) from higher-timeframe bars.
     */
    fun compute(tf: String, bars: List<CoreBar>, maxZones: Int = 8): HtfOverlayData {
        if (bars.size < 5) return HtfOverlayData(tf)
        val zones = mutableListOf<HtfZone>()
        val lastClose = bars.last().close

        // 1. Fair Value Gaps (3-candle imbalances not fully filled by the latest close)
        for (i in 2 until bars.size) {
            val a = bars[i - 2]
            val c = bars[i]
            if (c.low > a.high) {
                val bot = a.high
                val top = c.low
                if (lastClose >= bot) {
                    zones += HtfZone(tf, "FVG", bullish = true, top = top, bottom = bot, startTime = bars[i - 1].time)
                }
            } else if (c.high < a.low) {
                val top = a.low
                val bot = c.high
                if (lastClose <= top) {
                    zones += HtfZone(tf, "FVG", bullish = false, top = top, bottom = bot, startTime = bars[i - 1].time)
                }
            }
        }

        // 2. Order Blocks (last opposite candle before an impulsive displacement candle >= 1.8x body)
        for (i in 1 until bars.size - 1) {
            val prev = bars[i - 1]
            val imp = bars[i]
            val prevBody = kotlin.math.abs(prev.close - prev.open)
            val impBody = kotlin.math.abs(imp.close - imp.open)
            if (impBody <= 0.0 || impBody < max(prevBody * 1.8, (prev.high - prev.low) * 1.1)) continue
            if (prev.close < prev.open && imp.close > imp.open && imp.close > prev.high) {
                val top = max(prev.open, prev.close)
                val bot = prev.low
                if (lastClose >= bot) zones += HtfZone(tf, "OB", bullish = true, top = top, bottom = bot, startTime = prev.time)
            } else if (prev.close > prev.open && imp.close < imp.open && imp.close < prev.low) {
                val top = prev.high
                val bot = min(prev.open, prev.close)
                if (lastClose <= top) zones += HtfZone(tf, "OB", bullish = false, top = top, bottom = bot, startTime = prev.time)
            }
        }

        // 3. HTF EMA-50
        val ema = mutableListOf<Pair<Long, Double>>()
        val k = 2.0 / (50.0 + 1.0)
        var v = bars.first().close
        for (b in bars) {
            v = b.close * k + v * (1.0 - k)
            ema += b.time to v
        }

        return HtfOverlayData(
            tf = tf,
            zones = zones.takeLast(maxZones),
            ema50 = ema,
        )
    }
}
