package com.golddesk.mobile.chart

import java.util.Locale
import kotlin.math.abs
import kotlin.math.max

/**
 * Pure parts of the on-chart trade tags: the words on each tag, the money at a
 * level, and keeping tags apart when their lines are close. Same wording and
 * rules as the web chart (web/src/chart/tradeTags.ts). Nothing here makes up a
 * number: when the broker's terms are missing the money is null and the tag
 * shows only its label.
 */
object TradeTags {
    /** "Buy limit", "Sell stop", "Buy stop limit" from the broker's order kind. */
    fun pendingKindLabel(kind: String?, isBuy: Boolean): String {
        val k = (kind ?: "").lowercase(Locale.ROOT).replace(Regex("[^a-z]+"), " ").trim()
        val side = if (isBuy) "Buy" else "Sell"
        return when {
            k.contains("stop limit") -> "$side stop limit"
            k.contains("limit") -> "$side limit"
            k.contains("stop") -> "$side stop"
            else -> "$side order"
        }
    }

    /** Lots without float noise: 0.1 + 0.2 shows as 0.3, 1.0 as 1. */
    fun formatLots(volume: Double): String =
        java.math.BigDecimal(volume).setScale(8, java.math.RoundingMode.HALF_UP).stripTrailingZeros().toPlainString()

    /** Signed money in the account currency: "+12.50 GBP", "−3.20 GBP", "0.00 GBP". */
    fun formatMoney(amount: Double, currency: String?): String {
        val cur = if (currency.isNullOrEmpty()) "" else " $currency"
        if (!amount.isFinite()) return ""
        if (abs(amount) < 0.005) return "0.00$cur"
        return (if (amount > 0) "+" else "−") + String.format(Locale.UK, "%.2f", abs(amount)) + cur
    }

    /**
     * Profit or loss at [level] for [volume] lots from [entry], from the
     * broker's tick size and tick value. Null when those terms are missing or
     * unusable. Swap and commission are not included.
     */
    fun moneyAtLevel(isBuy: Boolean, entry: Double, level: Double, volume: Double, tickSize: Double?, tickValue: Double?): Double? {
        if (tickSize == null || tickValue == null || !(tickSize > 0) || !(tickValue > 0)) return null
        if (!(entry > 0 && level > 0 && volume > 0)) return null
        val dir = if (isBuy) 1 else -1
        return (level - entry) * dir * volume * tickValue / tickSize
    }

    /** "BUY 0.02 · +12.50 GBP" for an open position. */
    fun positionTagText(isBuy: Boolean, volume: Double, pnl: Double, currency: String?): String =
        (if (isBuy) "BUY" else "SELL") + " " + formatLots(volume) + " · " + formatMoney(pnl, currency)

    /** "Buy limit 0.01" for a pending order. */
    fun pendingTagText(kind: String?, isBuy: Boolean, volume: Double): String =
        pendingKindLabel(kind, isBuy) + " " + formatLots(volume)

    /** "SL −20.00 GBP", or just "SL" when the money cannot be worked out. */
    fun levelTagText(label: String, money: Double?, currency: String?): String =
        if (money == null) label else "$label ${formatMoney(money, currency)}"

    data class TargetTrade(val ticket: Long, val isPending: Boolean, val isBuy: Boolean, val entry: Double, val tp: Double)

    /**
     * Labels for each trade's take profit. When open positions on one side hold
     * different targets (partial targets), they read TP1, TP2, TP3 from nearest
     * to furthest; otherwise every target reads "TP".
     */
    fun targetLabels(trades: List<TargetTrade>): Map<Long, String> {
        val out = LinkedHashMap<Long, String>()
        for (buy in listOf(true, false)) {
            val legs = trades.filter { !it.isPending && it.isBuy == buy && it.tp > 0 }
            val distinct = legs.map { it.tp }.distinct()
            val levels = if (buy) distinct.sorted() else distinct.sortedDescending()
            for (t in legs) out[t.ticket] = if (levels.size > 1) "TP${levels.indexOf(t.tp) + 1}" else "TP"
        }
        for (t in trades) if (t.tp > 0 && !out.containsKey(t.ticket)) out[t.ticket] = "TP"
        return out
    }

    data class Tag(val y: Float, val h: Float)

    /**
     * Where to draw each tag so none overlap. `y` is the tag's wanted centre
     * (its line); the result keeps input order and gives each tag's centre
     * after stacking, [gap] pixels apart at least, kept inside [0, height].
     */
    fun stackTags(tags: List<Tag>, height: Float, gap: Float = 2f): List<Float> {
        val order = tags.indices.sortedWith(compareBy<Int>({ tags[it].y }, { it }))
        val top = FloatArray(tags.size)
        var floor = Float.NEGATIVE_INFINITY
        for (i in order) {
            val t = tags[i]
            val at = max(max(0f, t.y - t.h / 2), floor)
            top[i] = at
            floor = at + t.h + gap
        }
        // Pushed past the bottom: walk back up so the last tag fits.
        var ceiling = height
        for (k in order.indices.reversed()) {
            val i = order[k]
            if (top[i] + tags[i].h > ceiling) top[i] = ceiling - tags[i].h
            ceiling = top[i] - gap
        }
        return tags.indices.map { top[it] + tags[it].h / 2 }
    }
}
