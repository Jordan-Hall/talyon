package com.golddesk.mobile.data

import java.math.BigDecimal
import java.math.RoundingMode
import java.util.Locale

/** A firm's limits typed in as money (web trading/ModularDeskPanels.tsx). Nothing is filled in for the trader. */
data class OwnLimits(
    val start: String = "",
    val daily: String = "",
    val total: String = "",
    val trail: Boolean = false,
    val lock: String = "",
    val high: String = "",
    val best: String = "",
    val reset: String = "utc",
) {
    /** What to send. Throws in the trader's words when something typed cannot be used. */
    fun build(rules: PropRuleSetDto): PropRuleSetDto {
        fun n(typed: String, words: String): Double {
            val said = typed.replace(",", "").trim()
            if (said.isEmpty()) return 0.0
            return requireNotNull(said.toDoubleOrNull()?.takeIf { it.isFinite() && it >= 0.0 }) { "$words: use numbers only." }
        }
        val from = n(start, START)
        val limits = CustomLimitsDto(
            dailyLoss = n(daily, DAILY),
            totalLoss = n(total, TOTAL),
            trailDayEnd = trail,
            lockAt = if (trail) n(lock, LOCK).takeIf { it > 0.0 } else null,
            highestDayEnd = if (trail) n(high, HIGH) else 0.0,
        )
        val share = n(best, BEST)
        require(from > 0.0) { "Enter the starting balance of the account." }
        val old = rules.takeIf { it.enabled && it.custom != null }
        return PropRuleSetDto(
            enabled = true, presetName = "Custom", initialBalance = from,
            // The engine works these out from the money, for older apps.
            maxDailyLossPct = 0.0, maxTotalDrawdownPct = 0.0, drawdownKind = "static_initial",
            maxTradeRiskPct = old?.maxTradeRiskPct ?: 0.0, maxOpenRiskPct = old?.maxOpenRiskPct ?: 0.0,
            newsBlackoutMinutes = old?.newsBlackoutMinutes ?: 0,
            consistencyCapPct = share, blockedUtcHours = rules.blockedUtcHours, hardBlock = rules.hardBlock,
            dayReset = reset, custom = limits,
        )
    }

    companion object {
        const val START = "Starting balance of the account"
        const val DAILY = "Most you may lose in a day"
        const val TOTAL = "Most the account may fall in total"
        const val LOCK = "It stops moving up at (empty: never)"
        const val HIGH = "Highest balance a day has ended on so far"
        const val BEST = "Best day at most (% of the profit)"
        val RESETS = listOf(
            "utc" to "Midnight UTC",
            "chicago" to "5 pm in Chicago (US futures firms)",
            "broker" to "Midnight on the MT5 server (5 pm in New York)",
            "prague" to "Midnight in Prague",
        )

        fun of(rules: PropRuleSetDto): OwnLimits {
            if (!rules.enabled) return OwnLimits()
            val old = rules.custom ?: return OwnLimits(start = plain(rules.initialBalance))
            return OwnLimits(
                plain(rules.initialBalance), plain(old.dailyLoss), plain(old.totalLoss), old.trailDayEnd,
                plain(old.lockAt ?: 0.0), plain(old.highestDayEnd), plain(rules.consistencyCapPct), rules.dayReset ?: "utc",
            )
        }

        private fun plain(v: Double): String =
            if (!v.isFinite() || v <= 0.0) "" else BigDecimal(v).setScale(2, RoundingMode.HALF_UP).stripTrailingZeros().toPlainString()

        fun bestDay(b: BestDayDto, money: (Double) -> String): String {
            val cap = plain(b.capPct)
            val share = b.sharePct ?: return "Best day: no profit to compare it with yet. The most allowed is $cap% of the profit."
            val said = "Best day: ${money(b.best)}, ${String.format(Locale.UK, "%.0f", share)}% of the ${money(b.total)} profit"
            return if (b.within) "✓ $said. The most allowed is $cap%."
            else "▲ $said, above the $cap% allowed. ${money(b.needed)} more profit on other days would bring it within."
        }
    }
}
