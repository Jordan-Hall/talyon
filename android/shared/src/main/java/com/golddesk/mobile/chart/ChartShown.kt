package com.golddesk.mobile.chart

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

/**
 * What the Layout sheet can turn off, saved as `chart_show`: name -> true or
 * false, the same names in every app. One that is missing is shown, and a name
 * only another app knows stays as it came.
 */
object ChartShown {
    const val SWITCHES = "switches"
    const val TOOLS = "tools"
    const val TRADES = "trades"
    const val ALERTS = "alerts"
    const val DRAWINGS = "drawings"
    const val QUOTES = "quotes"
    const val GRID = "grid"
    const val COUNTDOWN = "countdown"
    const val CROSSHAIR = "crosshair"
    /** Where price is likely to end up. Off until it is asked for. */
    const val RANGE = "range"
    /** "warn_" and the engine's name for the warning. */
    const val WARN = "warn_"
    /** One more question before an order far larger than usual. On until it is turned off. */
    const val WARN_SIZE = "warn_size"

    /** Shown only when turned on. The rest are shown unless turned off. */
    val OPT_IN: Set<String> = setOf(RANGE, "warn_tiny", "warn_range")
    /** Only where the range may be shown at all. */
    val NEEDS_RANGE: Set<String> = setOf(RANGE, "warn_range")

    /** Each switch as the Layout sheet names it, and what it is about where the name alone does not say. */
    val WORDS: List<Triple<String, String, String?>> = listOf(
        Triple(SWITCHES, "Account under the market", "Which account you trade on, and whether it is armed"),
        Triple(TOOLS, "Drawing tools down the side", null),
        Triple(TRADES, "My trades and orders", null),
        Triple(ALERTS, "My alerts", null),
        Triple(DRAWINGS, "My drawings", null),
        Triple(QUOTES, "Bid and ask lines", null),
        Triple(GRID, "Grid", null),
        Triple(COUNTDOWN, "Time left on the candle", null),
        Triple(CROSSHAIR, "Crosshair", null),
        Triple(RANGE, "Where price is likely to end up", "Shaded behind the candles for the next 1, 4 and 24 hours the market is open. It can go further on the way"),
        Triple("warn_stuck", "Warn when a market has stopped moving", "On the order ticket. It never holds an order back"),
        Triple("warn_shuts", "Warn when a market shuts soon", "Where it has opened again further away than your stop before"),
        Triple("warn_roll", "Warn when currency spreads often jump", "Around 17:00 New York, on the order ticket"),
        Triple(WARN_SIZE, "Ask again before an unusually large order", "10 times your usual size or more, or more than your account can carry"),
        Triple("warn_tiny", "Warn when a stop is very close", null),
        Triple("warn_range", "Warn when a stop is closer than price usually ends after 1 hour", null),
    )
    val ALL: List<String> = WORDS.map { it.first }

    private fun saved(raw: String): JsonObject =
        (runCatching { Json.parseToJsonElement(raw) }.getOrNull() as? JsonObject) ?: JsonObject(emptyMap())

    /** The names that are not shown: turned off, or never turned on. */
    fun off(raw: String): Set<String> {
        val all = saved(raw)
        return ALL.filter { ((all[it] as? JsonPrimitive)?.takeIf { v -> !v.isString }?.booleanOrNull ?: (it !in OPT_IN)).not() }.toSet()
    }

    /** [raw] with one switch flipped and every other entry as it was. */
    fun with(raw: String, key: String, shown: Boolean): String =
        JsonObject(saved(raw) + (key to JsonPrimitive(shown))).toString()

    /** [raw] with everything as it starts: shown, and what has to be asked for off. */
    fun allShown(raw: String): String = ALL.filter { (it in off(raw)) != (it in OPT_IN) }.fold(raw) { all, key -> with(all, key, key !in OPT_IN) }
}

/**
 * What is on the chart but not drawn, saved as `chart_hidden`: a list of names
 * every app shares ("ema20", "rsi", "volume", "script:<id>").
 */
object ChartHidden {
    /** The volume docked on the candles, wherever it is. */
    const val VOLUME = "volume"
    /** The volume in a pane of its own, which only the phone has. */
    const val VOLUME_PANE = "volume_pane"
    const val COMPARE = "compare"
    /** Yesterday's, last week's and last month's highs and lows. */
    const val PERIOD_LEVELS = "period_levels"

    fun script(id: String) = "script:$id"

    /** The web app has one Bollinger and one VWAP; any other period keeps its number. */
    fun of(ind: Indicator): String = when {
        ind.kind == Indicator.BB -> if (ind.period == 20) "bollinger" else "bollinger${ind.period}"
        ind.kind == Indicator.VWAP -> if (ind.period == 1) "vwap" else "vwap${ind.period}"
        else -> ind.kind + ind.period
    }

    fun of(sub: SubChart): String = if (sub.kind == SubChart.VOLUME) VOLUME_PANE else sub.kind

    fun parse(raw: String): Set<String> =
        ((runCatching { Json.parseToJsonElement(raw) }.getOrNull() as? JsonArray).orEmpty())
            .mapNotNull { (it as? JsonPrimitive)?.takeIf { v -> v.isString }?.content }.toSet()

    /** [raw] with one name added or taken out, and every other entry as it came. */
    fun edited(raw: String, key: String, hidden: Boolean): String {
        val saved = (runCatching { Json.parseToJsonElement(raw) }.getOrNull() as? JsonArray).orEmpty()
        val rest = saved.filterNot { (it as? JsonPrimitive)?.takeIf { v -> v.isString }?.content == key }
        return JsonArray(if (hidden) rest + JsonPrimitive(key) else rest).toString()
    }

    fun encode(keys: Collection<String>): String = JsonArray(keys.distinct().map { JsonPrimitive(it) }).toString()
}
