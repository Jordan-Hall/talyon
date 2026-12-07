package com.golddesk.mobile.widget

/** What the Watchlist widget shows, as words. Free of Android types so it can be tested. */
data class WatchlistWidgetModel(
    val rows: List<WatchRow>,
    val empty: String,
) {
    companion object {
        /** Most market rows the widget draws. */
        const val MAX_ROWS = 4
        const val EMPTY = "Open the app to load your markets"

        /**
         * The rows to draw. The price is the engine's latest quote when the snapshot has one
         * (fresher than the home card's), and the change is worked out from today's candles when
         * [candles] has them, else the card's own change.
         */
        fun of(s: WidgetSnapshot?, candles: (String) -> CandleSet? = { null }, nowMs: Long = System.currentTimeMillis()): WatchlistWidgetModel {
            val rows = s?.watch.orEmpty().take(MAX_ROWS).map { r ->
                val quote = s?.quotes?.get(r.symbol)
                val price = if (quote != null && quote.bid > 0) quote.bid else r.price
                val bars = candles(r.symbol)?.bars.orEmpty().filter { it.valid }
                val pct = MarketsWidgetModel.dayChange(bars, price, nowMs, s?.serverOffsetS ?: 0L) ?: r.changePct
                r.copy(price = price, changePct = pct)
            }
            return WatchlistWidgetModel(rows, if (rows.isEmpty()) EMPTY else "")
        }

        /** "Gold  3,912.40  ▲ +0.42%"; the price shows "—" when unknown and the change "—" without an open. */
        fun line(r: WatchRow): String = "${name(r)}  ${WidgetWords.price(r.price, r.digits)}  ${WidgetWords.change(r.changePct)}"

        fun name(r: WatchRow): String = r.label.ifBlank { r.symbol }
    }
}
