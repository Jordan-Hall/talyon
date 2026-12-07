package com.golddesk.mobile.widget

/** One market as the markets widget draws it. Free of Android types so it can be tested. */
data class MarketRow(
    val symbol: String,
    val name: String,
    val price: String,
    val change: String,
    /** Today's change in percent, for the colour; null when unknown. */
    val changePct: Double?,
    /** A day of quarter-hour closes, oldest first, ending at the last price. */
    val closes: List<Double>,
    val high: Double?,
    val low: Double?,
    val digits: Int,
)

object MarketsWidgetModel {
    const val EMPTY = "Open the app to load your markets"
    private const val DAY_MS = 86_400_000L

    /**
     * The rows for [symbols]: the engine's live quote (else the watchlist card's price) and the
     * change since the first candle of the UTC day (else the card's change).
     */
    fun rows(symbols: List<String>, s: WidgetSnapshot?, candles: (String) -> CandleSet?, nowMs: Long): List<MarketRow> =
        symbols.take(WidgetConfig.MAX_MARKETS).map { sym ->
            val watch = s?.watch?.firstOrNull { it.symbol == sym }
            val quote = s?.quotes?.get(sym)
            val bars = candles(sym)?.bars.orEmpty().filter { it.valid }
            val digits = watch?.digits ?: quote?.digits ?: 2
            // The live quote first: it ticks with the stream, the card's price only when the card is shown.
            val price = when {
                quote != null && quote.bid > 0 -> quote.bid
                watch != null && watch.price > 0 -> watch.price
                bars.isNotEmpty() -> bars.last().c
                else -> 0.0
            }
            val offset = s?.serverOffsetS ?: 0L
            val pct = dayChange(bars, price, nowMs, offset) ?: watch?.changePct
            val closes = bars.map { it.c }.let { if (price > 0 && it.isNotEmpty()) it + price else it }
            val today = todayBars(bars, nowMs, offset).ifEmpty { bars }
            val hl = ChartGeometry.highLow(today)
            MarketRow(
                symbol = sym,
                name = watch?.label?.ifBlank { null } ?: sym,
                price = WidgetWords.price(price, digits),
                change = WidgetWords.change(pct),
                changePct = pct,
                closes = closes,
                high = hl?.first?.let { if (price > it) price else it },
                low = hl?.second?.let { if (price > 0 && price < it) price else it },
                digits = digits,
            )
        }

    /**
     * The bars of the broker's trading day that [nowMs] falls in: from 00:00 server time, which is
     * [offsetS] seconds ahead of UTC, so the change matches the D1 open the app's watchlist uses.
     * Bar times are UTC seconds.
     */
    fun todayBars(bars: List<WidgetBar>, nowMs: Long, offsetS: Long = 0L): List<WidgetBar> {
        val day = DAY_MS / 1000
        val start = Math.floorDiv(nowMs / 1000 + offsetS, day) * day - offsetS
        return bars.filter { it.t >= start }
    }

    /** Percent change from the broker day's first open to [price]; null without a bar today or a price. */
    fun dayChange(bars: List<WidgetBar>, price: Double, nowMs: Long, offsetS: Long = 0L): Double? {
        val first = todayBars(bars, nowMs, offsetS).firstOrNull() ?: return null
        if (price <= 0 || first.o <= 0) return null
        return (price - first.o) / first.o * 100.0
    }

    /** How many rows fit [heightDp], at least one, at most six. */
    fun fit(heightDp: Float, rowDp: Float = 36f, paddingDp: Float = 24f): Int =
        ((heightDp - paddingDp) / rowDp).toInt().coerceIn(1, WidgetConfig.MAX_MARKETS)
}
