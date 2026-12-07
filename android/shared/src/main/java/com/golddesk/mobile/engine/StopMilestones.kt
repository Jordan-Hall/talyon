package com.golddesk.mobile.engine

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlin.math.abs

/**
 * Which automatic stop moves are worth telling. The owner, 15 Nov: only the
 * first move to break-even and the first move into profit, per trade. Every
 * trailing step after that is quiet; the card already shows where the stop is.
 * A refused stop change is still told: that one needs a look.
 */
object StopMilestones {
    const val BREAKEVEN = "breakeven"
    const val PROFIT = "profit"

    /** How near entry a stop must be to count as break-even: 0.02% of the price (gold ~0.78, BTC ~19). */
    fun tolerance(entry: Double): Double = abs(entry) * 0.0002

    /** An automatic stop change (modify_position the engine sent by itself). */
    fun isAutoStopChange(d: JsonObject): Boolean {
        val auto = d["auto"]?.jsonPrimitive?.booleanOrNull ?: (d["auto"]?.jsonPrimitive?.content == "true")
        if (!auto) return false
        val cmd = runCatching { d["command"]?.jsonObject }.getOrNull() ?: return false
        return cmd["type"]?.jsonPrimitive?.content == "modify_position"
    }

    fun confirmed(d: JsonObject): Boolean =
        runCatching { d["result"]?.jsonObject?.get("ok")?.jsonPrimitive?.content == "true" }.getOrDefault(false)

    fun ticket(d: JsonObject): Long? =
        runCatching { d["command"]?.jsonObject?.get("ticket")?.jsonPrimitive?.longOrNull }.getOrNull()

    fun newStop(d: JsonObject): Double? =
        runCatching { d["command"]?.jsonObject?.get("sl")?.jsonPrimitive?.doubleOrNull }.getOrNull()

    /**
     * The milestone a stop at [sl] reaches, or null: [BREAKEVEN] within
     * [tolerance] of entry, [PROFIT] beyond it on the winning side. A stop
     * on the losing side, or none (0), reaches nothing.
     */
    fun reached(isBuy: Boolean, entry: Double, sl: Double): String? {
        if (sl <= 0.0 || entry <= 0.0) return null
        val ahead = if (isBuy) sl - entry else entry - sl
        val tol = tolerance(entry)
        return when {
            abs(ahead) <= tol -> BREAKEVEN
            ahead > tol -> PROFIT
            else -> null
        }
    }

    /**
     * The milestone to announce, given what was announced for this trade
     * already, or null. Profit first implies break-even passed.
     */
    fun toAnnounce(reached: String?, announced: Set<String>): String? = when (reached) {
        PROFIT -> if (PROFIT in announced) null else PROFIT
        BREAKEVEN -> if (BREAKEVEN in announced || PROFIT in announced) null else BREAKEVEN
        else -> null
    }

    /** Title and line for an announced milestone. */
    fun words(milestone: String, market: String, side: String, sl: Double, ticket: Long?): Pair<String, String> {
        val label = listOf(market, side).filter { it.isNotBlank() }.joinToString(" ")
        val tail = ticket?.let { " · #$it" } ?: ""
        return if (milestone == BREAKEVEN)
            "Stop at break-even${if (label.isBlank()) "" else " · $label"}" to "This trade can no longer lose$tail."
        else
            "Stop locks profit${if (label.isBlank()) "" else " · $label"}" to "Stop moved to ${trim(sl)}: profit is now locked in$tail."
    }

    private fun trim(v: Double): String = if (v == v.toLong().toDouble()) v.toLong().toString() else "%.2f".format(java.util.Locale.ROOT, v)

    /** What has been announced per ticket. In memory by default; the notifier keeps it on disk. */
    open class Log(private val cap: Int = 400) {
        protected val seen = LinkedHashMap<Long, MutableSet<String>>()
        open fun announced(ticket: Long): Set<String> = seen[ticket].orEmpty()
        open fun record(ticket: Long, milestone: String) {
            val set = seen.getOrPut(ticket) { mutableSetOf() }
            set += milestone
            if (milestone == PROFIT) set += BREAKEVEN
            while (seen.size > cap) seen.remove(seen.keys.first())
        }
    }

    /**
     * The whole decision for one auto stop-change event: (title, text) to
     * show, or null to stay quiet. [lookup] finds the open position by ticket. Refused changes are told by [TradeWords.autoMutation];
     * a change not confirmed yet is quiet (its ending is told if it fails).
     */
    fun decide(d: JsonObject, log: Log, lookup: (Long) -> com.golddesk.mobile.data.CorePosition?): Pair<String, String>? {
        if (!confirmed(d)) {
            if (TradeWords.isQuietAutoRefusal(d)) return null
            val told = TradeWords.autoMutation(d)
            return if (told.first.endsWith("not placed")) told else null
        }
        val ticket = ticket(d) ?: return null
        val sl = newStop(d) ?: return null
        val p = lookup(ticket) ?: return null
        val milestone = toAnnounce(reached(p.isBuy, p.priceOpen, sl), log.announced(ticket)) ?: return null
        log.record(ticket, milestone)
        return words(milestone, com.golddesk.mobile.ui.marketName(p.symbol), if (p.isBuy) "Buy" else "Sell", sl, ticket)
    }
}
