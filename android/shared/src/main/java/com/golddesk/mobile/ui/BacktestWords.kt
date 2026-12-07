package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.BacktestMoney
import com.golddesk.mobile.data.MonthReturn
import com.golddesk.mobile.data.BucketStats
import com.golddesk.mobile.data.HoursGrid
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyBuilder

/** The words of a backtest's session table and "Trade only these hours". Free of Compose so it can be tested. */
object BacktestWords {
    /** "▲ +2.40R" / "▼ −1.10R" / "0.00R": the sign and an arrow, so colour is never the only clue. */
    fun r(v: Double): String = when {
        v >= 0.005 -> "${Glyph.UP} ${signed(v)}R"
        v <= -0.005 -> "${Glyph.DOWN} ${signed(v)}R"
        else -> "0.00R"
    }

    /** "12 · 58% won · avg ▲ +0.21R". */
    fun detail(b: BucketStats): String {
        if (b.trades == 0) return "No trades"
        val decided = b.wins + b.losses
        val won = if (decided > 0) "${Math.round(b.wins * 100.0 / decided)}% won" else "no wins or losses"
        return "${b.trades} · $won · avg ${r(b.averageR)}"
    }

    /** The rows that lost over the run, by name: sessions first, then days. */
    fun losers(b: Backtest): List<String> =
        (b.bySession.sessions + b.bySession.days).filter { it.trades > 0 && it.totalR < 0 }.map { it.label.substringBefore(" (") }

    /** "▲ Lost in Asia and Monday." or null when nothing lost. */
    fun losersLine(b: Backtest): String? {
        val names = losers(b)
        if (names.isEmpty()) return null
        val list = if (names.size == 1) names[0] else names.dropLast(1).joinToString(", ") + " and " + names.last()
        return "${Glyph.UP} Lost in $list."
    }

    /** What "Trade only these hours" keeps, in one line, or why it is not offered. */
    fun hoursOffer(b: Backtest): String = b.bySession.suggestedUkHours?.let { "Keeps ${HoursGrid.line(it)}: the hours that made money on 5 or more trades." }
        ?: "No hours made money on 5 or more trades, so there is nothing to keep yet."

    /**
     * A switched-off copy of [st] that trades only [mask] (UK hours), named so
     * it is easy to find. Its walk-forward evidence is dropped: the copy is
     * untested and has to be tested again before it may trade.
     */
    fun hoursCopy(st: Strategy, mask: List<Int>, id: String = StrategyBuilder.newId()): Strategy =
        StrategyBuilder.duplicate(st, id).copy(
            name = (st.name + ", best hours").take(60), enabled = false, alert = false, evidence = null,
            session = HoursGrid.painted(st.session, mask),
        )

    /** The data the replay read its exits from, as its badge says it. */
    fun quality(b: Backtest): String = when (b.dataQuality) {
        "ticks" -> "Real ticks"
        "m1" -> "M1 path"
        else -> "Bars only"
    }

    /** What the badge means, in one line. The data note is shown on its own, under the badge. */
    fun qualityHint(b: Backtest): String = when (b.dataQuality) {
        "ticks" -> "Exits were read from real ticks."
        "m1" -> "Exits were read minute by minute, so the stop or target reached first decides."
        else -> "Exits were read from whole candles: when one reaches both the stop and the target, it counts as the stop."
    }

    /** "£10,420": a balance, whole units with thousands marks, in [currency] ("10,420" when it is not known). */
    fun amount(v: Double, currency: String = ""): String = Money.format(v, currency, decimals = 0)

    /** "▲ +£420" / "▼ −£57" / "£0": money with its sign and arrow, in [currency]. */
    fun signedMoney(v: Double, currency: String = ""): String = Money.words(v, currency, decimals = 0)

    /** "▲ +4.20%" / "▼ −1.10%". */
    fun signedPct(v: Double): String = when {
        v >= 0.005 -> "${Glyph.UP} ${signed(v)}%"
        v <= -0.005 -> "${Glyph.DOWN} ${signed(v)}%"
        else -> "0.00%"
    }

    /** "From 10,000 at 0.5% a trade" plus ", compounding" when each trade risks the balance it has then. */
    fun moneyTitle(m: BacktestMoney): String =
        "From ${amount(m.startBalance, m.currency)} at ${"%.2f".format(java.util.Locale.UK, m.riskPct).trimEnd('0').trimEnd('.')}% a trade" +
            if (m.compounding) ", compounding" else ""

    /** "10,000 → 10,420: ▲ +420 (▲ +4.20%)". */
    fun moneyHeadline(m: BacktestMoney): String =
        "${amount(m.startBalance, m.currency)} → ${amount(m.endBalance, m.currency)}: ${signedMoney(m.netProfit, m.currency)} (${signedPct(m.returnPct)})"

    /** "Largest drop ▼ −3.10% (▼ −312) from a high." */
    fun drawdownLine(m: BacktestMoney): String =
        if (m.maxDrawdownPct < 0.005) "It never fell below a high."
        else "Largest drop ${Glyph.DOWN} ${Glyph.MINUS}${"%.2f".format(java.util.Locale.UK, m.maxDrawdownPct)}% (${signedMoney(-m.maxDrawdownMoney, m.currency)}) from a high."

    /** "Sharpe 1.20 · Sortino 1.80 · Calmar 0.90 · SQN 1.40", or why there are none. */
    fun ratiosLine(m: BacktestMoney): String =
        if (m.tradesSized < 2) "Too few trades for Sharpe, Sortino, Calmar or SQN."
        else listOf("Sharpe" to m.sharpe, "Sortino" to m.sortino, "Calmar" to m.calmar, "SQN" to m.sqn)
            .joinToString(" · ") { (k, v) -> "$k ${"%.2f".format(java.util.Locale.UK, v).replace("-", Glyph.MINUS)}" }

    /** "Below a high for up to 31 days. Longest losing run 3. Average ▲ +67 a trade." */
    fun staminaLine(m: BacktestMoney): String {
        val days = Math.round(m.maxDrawdownDays)
        val below = when { m.maxDrawdownDays <= 0.0 -> null; days < 1 -> "Below a high for under a day."; days == 1L -> "Below a high for up to 1 day."; else -> "Below a high for up to $days days." }
        val streak = "Longest losing run ${m.longestLosingStreak}."
        val avg = "Average ${signedMoney(m.expectancy, m.currency)} a trade."
        return listOfNotNull(below, streak, avg).joinToString(" ")
    }

    /** Trades the balance could not size at the minimum lot, or null when there were none. */
    fun tooSmallLine(m: BacktestMoney): String? = when (m.tradesTooSmall) {
        0 -> null
        1 -> "1 trade needed less than the smallest lot at this risk, so it was left out of the money results."
        else -> "${m.tradesTooSmall} trades needed less than the smallest lot at this risk, so they were left out of the money results."
    }

    /** "Jan 2026" from "2026-01". */
    fun monthLabel(m: MonthReturn): String {
        val parts = m.month.split("-")
        val n = parts.getOrNull(1)?.toIntOrNull() ?: return m.month
        val names = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
        return "${names.getOrElse(n - 1) { m.month }} ${parts[0]}"
    }

    /** The trade list as CSV, oldest first, times in UTC. */
    fun csv(b: Backtest): String {
        val fmt = java.text.SimpleDateFormat("yyyy-MM-dd HH:mm", java.util.Locale.UK).apply { timeZone = java.util.TimeZone.getTimeZone("UTC") }
        fun t(s: Long) = if (s > 0) fmt.format(java.util.Date(s * 1000)) else ""
        fun n(v: Double, d: Int) = String.format(java.util.Locale.US, "%.${d}f", v)
        fun q(s: String) = if (s.any { it == ',' || it == '"' || it == '\n' }) "\"" + s.replace("\"", "\"\"").replace('\n', ' ') + "\"" else s
        return buildString {
            // The money the test started from, as the engine used it, above the trade columns.
            append("start_balance,${if (b.money.startBalance > 0) n(b.money.startBalance, 2) else ""}\n")
            append("compounding,${if (b.money.compounding) "on" else "off"}\n")
            append("signal_time_utc,entry_time_utc,exit_time_utc,symbol,side,entry,exit,stop,target,lots,r,profit,mae_r,mfe_r,outcome,reason\n")
            for (x in b.sample) {
                append(listOf(t(x.time), t(x.entryTime), t(x.exitTime), b.symbol, x.side, n(x.entry, 5), n(x.exit, 5), n(x.stop, 5), n(x.target, 5),
                    n(x.lots, 2), n(x.r, 3), n(x.profit, 2), n(x.maeR, 3), n(x.mfeR, 3), x.outcome, q(x.reason)).joinToString(","))
                append('\n')
            }
        }
    }

    /** What the export holds when the list is shorter than the trades. */
    fun csvNote(b: Backtest): String? =
        if (!b.tradesListedAll && b.sample.size < b.trades) "The export holds the first ${b.sample.size} of the ${b.trades} trades." else null

    const val HOURS_SAVED = "Saved a copy that trades only these hours. It is off: test it before you turn it on."
}
