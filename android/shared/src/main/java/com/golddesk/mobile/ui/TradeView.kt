package com.golddesk.mobile.ui

import com.golddesk.mobile.data.ChannelRules
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.ManagedTrade
import com.golddesk.mobile.data.tradeLimits
import com.golddesk.mobile.trading.TradeMath

/**
 * The arithmetic behind a trade card, kept out of the composable so it is
 * tested: how far a level is in pips, what reaching it is worth, and which of
 * the channel's targets is next and what the desk will do there.
 */
object TradeView {
    /** Signed pips from [from] to [to], positive in the trade's favour. */
    fun pips(buy: Boolean, from: Double, to: Double, pip: Double): Double? =
        if (pip <= 0 || from <= 0 || to <= 0) null else (to - from) * (if (buy) 1 else -1) / pip

    /** Money made (+) or lost (−) if price goes from [entry] to [level]. */
    fun cashAt(buy: Boolean, entry: Double, level: Double, volume: Double, spec: CoreSpec?): Double? {
        if (spec == null || spec.tickSize <= 0 || spec.tickValue <= 0 || entry <= 0 || level <= 0) return null
        return (level - entry) * (if (buy) 1 else -1) / spec.tickSize * spec.tickValue * volume
    }

    /** One of the channel's targets: its number (TP1 = 1) and price. */
    data class Target(val n: Int, val price: Double)

    /**
     * The first target price has not yet reached, in the trade's direction.
     * Worked out from price, not from the engine's own progress (which the
     * app is not sent), so it is labelled "next target", never "done".
     */
    fun nextTarget(buy: Boolean, current: Double, targets: List<Double>): Target? {
        if (current <= 0) return null
        return targets.withIndex().firstOrNull { (_, t) -> t > 0 && if (buy) t > current else t < current }?.let { Target(it.index + 1, it.value) }
    }

    /** What the channel's plan does at TP[n], in words, or null when it does nothing there. */
    fun planAt(rules: ChannelRules?, n: Int): String? {
        val step = rules?.takeProfitPlan?.firstOrNull { it.target == n } ?: return null
        val close = if (step.closePct > 0) "close ${ChannelRules.fmt(step.closePct)}%" else null
        val stop = when (step.stopAfter) {
            "breakeven" -> "stop to breakeven"
            "previous_target" -> if (n <= 1) "stop to breakeven" else "stop to TP${n - 1}"
            else -> null
        }
        return listOfNotNull(close, stop).joinToString(", ").ifEmpty { null }
    }

    /** "+12.3 pips" / "−4.0 pips". */
    fun pipText(p: Double?): String = p?.let { signed(it, 1) + " pips" } ?: "—"

    /** One-tap fast Manage actions currently available on an active position. */
    data class FastActions(
        /** Entry-level breakeven stop price when price and broker limits allow moving SL to BE; null otherwise. */
        val breakevenPrice: Double?,
        /** Current net profit when the position is in profit (> 0.004); null when flat or in drawdown. */
        val takeProfit: Double?,
    ) {
        val any: Boolean get() = breakevenPrice != null || takeProfit != null
    }

    /** Which one-tap Manage actions apply right now for [trade]. */
    fun fastActions(
        trade: ManagedTrade,
        spec: CoreSpec?,
        quote: CoreTick?,
        now: Long,
        net: Double,
    ): FastActions {
        if (trade.pending) return FastActions(null, null)
        val fresh = quote != null && TradeMath.fresh(now, quote.timeMs, 60_000)
        val bePrice = if (fresh && spec != null) {
            TradeMath.breakeven(trade.buy, trade.entry, trade.sl, quote.bid, quote.ask, spec.tradeLimits())
                .takeIf { it.available }?.price
        } else null
        val profit = net.takeIf { it.isFinite() && it > 0.004 }
        return FastActions(breakevenPrice = bePrice, takeProfit = profit)
    }
}
