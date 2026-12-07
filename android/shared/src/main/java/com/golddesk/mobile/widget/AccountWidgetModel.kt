package com.golddesk.mobile.widget

/** What the Account widget shows, as words. Free of Android types so it can be tested. */
data class AccountWidgetModel(
    val equity: String,
    val today: String,
    /** True for a gain, false for a loss, null for flat or unknown. */
    val todayUp: Boolean?,
    val state: String,
    val age: String,
) {
    companion object {
        fun of(s: WidgetSnapshot?, nowMs: Long): AccountWidgetModel {
            if (s == null) return AccountWidgetModel("", "", null, "Open the app to connect an account", "")
            val change = s.today
            val up = when {
                change == null -> null
                change > 0.004 -> true
                change < -0.004 -> false
                else -> null
            }
            return AccountWidgetModel(
                equity = WidgetWords.equityLine(s),
                today = WidgetWords.todayLine(s),
                todayUp = up,
                state = WidgetWords.stateLine(s),
                age = WidgetWords.ageLine(s.atMs, nowMs),
            )
        }

        /** "Equity · GBP", or "Equity" without a currency. */
        fun label(s: WidgetSnapshot): String = if (s.currency.isBlank()) "Equity" else "Equity · ${s.currency}"

        /** Today's change: "▲ +3.20 today" ([words]) or "▲ +3.20"; "Today —" before the day's start is known. */
        fun change(s: WidgetSnapshot, cents: Boolean, words: Boolean): String {
            val t = s.today ?: return if (words) "Today: open the app" else "Today —"
            return WidgetWords.signedMoney(t, cents) + if (words) " today" else ""
        }
    }
}
