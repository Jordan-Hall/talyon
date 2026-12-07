package com.golddesk.mobile.widget

import com.golddesk.mobile.ui.moneyWords

/** What the Open trades widget shows, as words. Free of Android types so it can be tested. */
data class TradesWidgetModel(
    val header: String,
    val rows: List<String>,
    val more: String,
    val empty: String,
    val age: String,
) {
    companion object {
        /** Most trade lines the widget draws. */
        const val MAX_LINES = 8

        /** "Buy XAUUSD 0.02" for the left of a row, with " · no stop" when the trade has none. */
        fun left(r: WidgetRow): String {
            val side = if (r.buy) "Buy" else "Sell"
            val lots = String.format(java.util.Locale.UK, "%.2f", r.lots)
            return "$side ${r.symbol} $lots" + if (r.noStop) " · no stop" else ""
        }

        /** "▲ +24.10" for the right of a row; whole amounts when [cents] is false. */
        fun right(r: WidgetRow, cents: Boolean = true): String = WidgetWords.signedMoney(r.net, cents)

        /** "1 open trade", "3 open trades". */
        fun count(s: WidgetSnapshot): String {
            val n = s.rows.size + s.moreRows
            return if (n == 1) "1 open trade" else "$n open trades"
        }

        fun of(s: WidgetSnapshot?, nowMs: Long): TradesWidgetModel {
            if (s == null) return TradesWidgetModel("Open trades", emptyList(), "", "Open the app to connect an account", "")
            val none = s.rows.isEmpty() && s.moreRows <= 0
            return TradesWidgetModel(
                header = if (none) "Open trades" else "Open trades · " + moneyWords(s.openNet, ""),
                rows = s.rows.take(MAX_LINES).map { WidgetWords.tradeRow(it) },
                more = if (s.moreRows > 0) "and ${s.moreRows} more" else "",
                empty = if (none) "Nothing open" else "",
                age = WidgetWords.ageLine(s.atMs, nowMs),
            )
        }
    }
}
