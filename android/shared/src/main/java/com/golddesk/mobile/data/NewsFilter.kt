package com.golddesk.mobile.data

/**
 * Which calendar events the chart marks, and what the News screen says about
 * the calendar itself. Pure, so both are unit-tested against a real `/calendar`
 * body rather than trusted to the screens.
 */
object NewsFilter {

    /** The importances at or above the owner's minimum ("high", "medium", "low"). */
    fun importances(min: String): Set<String> = when (min.lowercase()) {
        "low" -> setOf("high", "medium", "low")
        "medium" -> setOf("high", "medium")
        else -> setOf("high")
    }

    /**
     * The currencies that bear on [symbol]: its own two, plus USD, which moves
     * everything. Broker suffixes ("XAUUSD.r", "EURUSDm") are ignored.
     */
    fun currencies(symbol: String): Set<String> {
        val sym = symbol.uppercase()
        return buildSet {
            add("USD")
            if (sym.length >= 6) { add(sym.substring(0, 3)); add(sym.substring(3, 6)) }
        }
    }

    /** The events a chart of [symbol] marks. Case-blind: the engine sends "high". */
    fun forChart(events: List<CalendarReading>, symbol: String, minImportance: String): List<CalendarReading> {
        val want = importances(minImportance)
        val ccy = currencies(symbol)
        return events.filter { it.importance.lowercase() in want && it.currency.uppercase() in ccy }
    }

    /** Still to come: the feed carries no actuals, so time decides, not `released`. */
    fun isUpcoming(e: CalendarReading): Boolean = !e.released && e.secondsAway > 0

    /**
     * One line about the calendar itself: why it is empty or old, or how
     * fresh it is. Never silence: an empty list with no reason looks like a
     * quiet week, which is exactly the wrong thing to believe on NFP day.
     */
    fun status(view: CalendarView): String {
        view.note?.takeIf { it.isNotBlank() }?.let { return it }
        if (!view.ok) return "News is not available from the engine right now."
        val age = view.ageSecs ?: return "News loaded."
        return "News is ${age(age)} old · refreshes every 30 min"
    }

    fun age(secs: Long): String = when {
        secs < 60 -> "under a minute"
        secs < 3600 -> "${secs / 60} min"
        secs < 86_400 -> "${secs / 3600} h ${secs % 3600 / 60} min"
        else -> "${secs / 86_400} days"
    }
}
