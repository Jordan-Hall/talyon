package com.golddesk.mobile.widget

/** What the Risk guard widget shows, as words and a meter. Free of Android types so it can be tested. */
data class GuardWidgetModel(
    val line: String,
    /** Share of today's loss limit used, 0..1. */
    val used: Float,
    val stopped: Boolean,
    val age: String,
) {
    companion object {
        fun of(s: WidgetSnapshot?, nowMs: Long): GuardWidgetModel {
            if (s == null) return GuardWidgetModel("Open the app to connect an account", 0f, false, "")
            val limit = s.lossLimit
            val share = if (limit > 0) (s.lossUsed / limit).toFloat().coerceIn(0f, 1f) else 0f
            return GuardWidgetModel(
                line = WidgetWords.guardLine(s),
                used = share,
                stopped = limit > 0 && s.lossUsed >= limit,
                age = WidgetWords.ageLine(s.atMs, nowMs),
            )
        }

        /** "38%": the share used, whole. */
        fun percentUsed(used: Float): String = "${Math.round(used.coerceIn(0f, 1f) * 100)}%"

        /** The guard line; on a narrow widget the amounts are whole so the line stays on one row. */
        fun line(s: WidgetSnapshot, cents: Boolean): String = when {
            s.lossLimit <= 0 -> "No daily limit set"
            s.lossUsed >= s.lossLimit -> "Stopped for today"
            else -> "${WidgetWords.money(s.lossUsed, cents)} of ${WidgetWords.money(s.lossLimit, cents)} used today"
        }
    }
}
