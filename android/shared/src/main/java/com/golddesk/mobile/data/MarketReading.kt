package com.golddesk.mobile.data

import kotlinx.serialization.Serializable

/** One thing the market reader sees on the chart (gd-core market_read.rs `Note`). */
@Serializable
data class MarketNote(
    val kind: String = "", val text: String = "", val levels: List<Double> = emptyList(),
    /** What traders commonly watch for when the chart shows this: general education, never a call. */
    val watch: String = "",
)

/** What a chart is showing now, in words. It describes; it never says where price will go. */
@Serializable
data class MarketReading(
    val symbol: String = "",
    val timeframe: String = "",
    val price: Double = 0.0,
    val notes: List<MarketNote> = emptyList(),
    val caution: String = "",
) {
    companion object {
        /** A short heading for each kind of note. */
        fun heading(kind: String): String = when (kind) {
            "structure" -> "Direction"
            "liquidity_above" -> "Above price"
            "liquidity_below" -> "Below price"
            "session" -> "Session range"
            "candle" -> "Bigger candle"
            "sweep" -> "Just happened"
            "pattern" -> "Shape forming"
            else -> "Also"
        }
    }
}
