package com.golddesk.mobile.orderflow

import java.util.Locale

/** One line of the tape: a trade (or a sweep of several fills) in plain words. */
data class TapeRow(
    val timeMs: Long,
    val buy: Boolean,
    /** Plain price, already shifted onto the chart. */
    val price: Double,
    /** In the stream's own units: coins or contracts. */
    val size: Double,
    val big: Boolean,
    val text: String,
)

/** The tape's rows, free of Compose so they are tested. */
object TapeRows {
    /**
     * Newest first. Drops prints smaller than [minSize] (coins or contracts),
     * shifts prices by [priceOffset] (the chart alignment), marks `big` at or
     * above [bigSize], and keeps at most [max] rows.
     */
    fun of(
        prints: List<OfPrint>,
        minSize: Double,
        bigSize: Double,
        priceOffset: Double,
        lot: Long,
        qd: Int,
        pd: Int,
        max: Int = 60,
    ): List<TapeRow> {
        if (max <= 0) return emptyList()
        val whole = qd == 0 && lot == 1L
        val digits = pd.coerceIn(0, 1)
        val out = ArrayList<TapeRow>()
        for (p in prints.sortedByDescending { it.ms }) {
            val size = OrderFlowWords.coins(p.lots, lot, qd)
            if (size < minSize - 1e-9) continue
            val price = OrderFlowAlign.price(p.price, pd) + priceOffset
            val buy = p.side > 0
            val sizeText = if (whole) String.format(Locale.UK, "%,.0f", size) else OrderFlowWords.size(size)
            val priceText = String.format(Locale.UK, "%,.${digits}f", price)
            var text = (if (buy) "▲ " else "▼ ") + sizeText + " at " + priceText
            if (p.levels > 1) {
                text += " · ${p.fills} ${if (p.fills == 1L) "fill" else "fills"}, ${p.levels} levels"
            }
            out.add(TapeRow(p.ms, buy, price, size, size >= bigSize - 1e-9, text))
            if (out.size >= max) break
        }
        return out
    }
}
