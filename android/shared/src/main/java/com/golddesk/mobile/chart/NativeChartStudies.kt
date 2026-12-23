package com.golddesk.mobile.chart

import com.golddesk.mobile.engine.EngineNative

/** Build a complete cache on a worker. No HTTP, WebView or running engine needed. */
object NativeChartStudies {
    /** The candles VWAP reads, besides the closes; null leaves VWAP out. */
    class Candles(val times: LongArray, val highs: DoubleArray, val lows: DoubleArray, val volumes: DoubleArray, val offsetNow: Long)

    fun calculate(
        closes: DoubleArray, version: Int, indicators: List<Indicator>, panes: List<SubChart>, candles: Candles? = null, lengths: MacdLengths = MacdLengths(),
    ): SeriesCache {
        val cache = SeriesCache()
        // VWAP is worked out here, not by the engine library, so it needs no native build.
        for (ind in indicators.filter { it.kind == Indicator.VWAP }) {
            val c = candles ?: continue
            val (mid, sd) = vwapBands(c.times, c.highs, c.lows, closes, c.volumes, closes.size, ind.period >= 7, c.offsetNow)
            cache.get("vwap-mid:${ind.period}", version) { mid }
            cache.get("vwap-sd:${ind.period}", version) { sd }
        }
        @Suppress("NAME_SHADOWING") val indicators = indicators.filter { it.kind != Indicator.VWAP }
        if (indicators.isEmpty() && panes.none { it.kind != SubChart.VOLUME }) return cache
        check(EngineNative.available()) { "Native chart studies unavailable in this build" }
        fun study(kind: Int, period: Int): DoubleArray {
            val result = EngineNative.chartStudy(closes, kind, period)
            check(result.size == closes.size * if (kind == 4) 3 else 1) { "Native chart study ABI mismatch" }
            return result
        }
        for (indicator in indicators) {
            when (indicator.kind) {
                Indicator.BB -> {
                    cache.get("bb-mid:${indicator.period}", version) { study(1, indicator.period) }
                    cache.get("bb-sd:${indicator.period}", version) { study(2, indicator.period) }
                }
                else -> cache.get(indicator.id, version) { study(if (indicator.kind == Indicator.SMA) 1 else 0, indicator.period) }
            }
        }
        for (pane in panes) {
            when (pane.kind) {
                SubChart.RSI -> cache.get("rsi:${pane.period}", version) { study(3, pane.period) }
                // The engine library works out 12/26/9 only; other lengths are worked out here the same way.
                SubChart.MACD -> if (lengths != MacdLengths()) cache.getTriple(lengths.id, version) { macd(closes, closes.size, lengths.fast, lengths.slow, lengths.signal) }
                else cache.getTriple(lengths.id, version) {
                    val packed = study(4, 14)
                    val n = closes.size
                    Triple(packed.copyOfRange(0, n), packed.copyOfRange(n, 2*n), packed.copyOfRange(2*n, 3*n))
                }
            }
        }
        return cache
    }
}
