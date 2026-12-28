package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import com.golddesk.mobile.data.CalendarReading
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.NewsFilter

/**
 * The words and numbers Home shows, kept free of Compose so they can be
 * tested. Nothing here estimates: when the engine has not said something,
 * the answer is null and Home says where to find it instead.
 */
object HomeWords {
    fun greeting(hour: Int): String = when (hour) {
        in 5..11 -> "Good morning"
        in 12..17 -> "Good afternoon"
        else -> "Good evening"
    }

    /**
     * Today's change in money: equity now against what the account was worth
     * when the day began, as the engine recorded it. Null from an engine that
     * does not say (an older desk with the daily target off).
     */
    fun todayChange(state: CoreState): Double? =
        (state.today?.startEquity?.takeIf { it > 0 } ?: state.dailyTarget?.startEquity?.takeIf { it > 0 })?.let { state.equity - it }

    /** The same for a limit in percent, which is carried over money paid in or out. */
    fun limitChange(state: CoreState): Double? = state.today?.takeIf { it.moneyMoved }?.let { state.equity - it.forPercent } ?: todayChange(state)

    /** How far down the day is against a limit, in percent: said when money moved today, as an amount would then not be what was lost. */
    fun lossPercentLine(g: LossGuard.Guard, limitPct: Double): String =
        String.format(java.util.Locale.UK, "Today's loss limit: down %.1f%% of %s%%", g.used / g.limit * limitPct, if (limitPct % 1.0 == 0.0) limitPct.toInt().toString() else String.format(java.util.Locale.UK, "%.1f", limitPct))

    /**
     * The change since the oldest earlier day the engine kept, with that day's
     * start: equity now against that day's close. Null until there is one.
     */
    fun sinceChange(state: CoreState): Pair<Double, Long>? {
        val first = state.today?.days?.filter { it.equity > 0 }?.minByOrNull { it.dayMs } ?: return null
        if (state.equity <= 0) return null
        return (state.equity - first.equity) to first.dayMs
    }

    /** "Gold 3858.00–3862.00" for a signal waiting, or "Gold at market". */
    fun waitingLine(p: com.golddesk.mobile.data.CorePending, label: String): String {
        val entries = p.plan.legs.map { it.entry }.filter { it > 0 }
        fun f(v: Double) = String.format(java.util.Locale.UK, "%.2f", v)
        return when {
            entries.isEmpty() -> "$label at market"
            entries.max() - entries.min() < 0.005 -> "$label ${f(entries.min())}"
            else -> "$label ${f(entries.min())}–${f(entries.max())}"
        }
    }

    /** "now", "2 min", "3 h", "2 d": how long ago, short enough for the end of a row. */
    fun ago(atMs: Long, nowMs: Long): String {
        val min = (nowMs - atMs).coerceAtLeast(0) / 60_000
        return when { min < 1 -> "now"; min < 60 -> "$min min"; min < 1440 -> "${min / 60} h"; else -> "${min / 1440} d" }
    }

    /** What the loss limit does and when it starts again, or that it has been reached. */
    fun guardRule(g: LossGuard.Guard?, all: Boolean, limitPct: Double, currency: String, moneyMoved: Boolean = false): String {
        val what = if (all) "trades" else "copied and strategy trades"
        val pct = (if (limitPct % 1.0 == 0.0) limitPct.toInt().toString() else String.format(java.util.Locale.UK, "%.1f", limitPct)) + "%"
        return when {
            g == null -> "New $what stop for the day once it is down $pct. Starts again at 00:00 UTC."
            g.usedPct >= 1f -> "Reached. No new $what until 00:00 UTC."
            moneyMoved -> "New $what stop for the day once it is down $pct. Starts again at 00:00 UTC."
            else -> "New $what stop for the day at ${Money.format(-g.limit, currency)}. Starts again at 00:00 UTC."
        }
    }

    /** "2 losing trades today, 2 in a row", or null with none. */
    fun lossesLine(losses: Int, streak: Int): String? = when {
        losses <= 0 -> null
        streak >= 2 -> "$losses losing trades today, $streak in a row"
        losses == 1 -> "1 losing trade today"
        else -> "$losses losing trades today"
    }

    /** One open trade's second line: "Stop locks +19.4 pips, +14.61 · target 57.7 pips away". */
    fun tradeLine(p: com.golddesk.mobile.data.CorePosition, spec: com.golddesk.mobile.data.CoreSpec?, current: Double): String {
        val pip = spec?.pipSize ?: 0.0
        val stop = if (p.sl <= 0) "No stop" else "Stop " +
            stopWords(TradeView.pips(p.isBuy, p.priceOpen, p.sl, pip), TradeView.cashAt(p.isBuy, p.priceOpen, p.sl, p.volume, spec)).replace(10.toChar().toString(), ", ")
        val away = TradeView.pips(p.isBuy, current, p.tp, pip)
        val target = when {
            p.tp <= 0 -> "no target"
            away == null -> "target set"
            else -> "target " + String.format(java.util.Locale.UK, "%.1f", kotlin.math.abs(away)) + " pips away"
        }
        return "$stop · $target"
    }

    /** Open profit or loss across every position, swap and commission included. */
    fun openProfit(state: CoreState): Double = state.positions.sumOf { it.net }

    /** "2 open trades · 1 pending order · 1 signal waiting", or what is true when nothing is. */
    fun deskLine(open: Int, pending: Int, waiting: Int): String {
        val parts = buildList {
            if (open > 0) add("$open open ${if (open == 1) "trade" else "trades"}")
            if (pending > 0) add("$pending pending ${if (pending == 1) "order" else "orders"}")
            if (waiting > 0) add("$waiting ${if (waiting == 1) "signal" else "signals"} waiting")
        }
        return if (parts.isEmpty()) "Nothing open and no signal waiting." else parts.joinToString(" · ")
    }

    /**
     * The sentence at the top of Today, from real state: "Armed. 2 trades
     * open, 1 signal waiting." or "Disarmed. Nothing open, no signal
     * waiting." [waiting] is null until the first read of the signals, and
     * then nothing is said about them rather than a guess.
     */
    fun statusLine(hasAccount: Boolean, connected: Boolean, armed: Boolean, open: Int, pending: Int, waiting: Int?, paper: Boolean = false): String {
        if (!hasAccount) return "No account connected."
        if (!connected) return "Not connected to your broker."
        val parts = buildList {
            if (open > 0) add("$open ${if (open == 1) "trade" else "trades"} open")
            if (pending > 0) add("$pending pending ${if (pending == 1) "order" else "orders"}")
            if (open <= 0 && pending <= 0) add("Nothing open")
            when {
                waiting == null -> {}
                waiting > 0 -> add("$waiting ${if (waiting == 1) "signal" else "signals"} waiting")
                else -> add("no signal waiting")
            }
        }
        return (if (paper) "" else if (armed) "Armed. " else "Disarmed. ") + parts.joinToString(", ") + "."
    }

    /** "£4.10" for the currencies with a sign, "4.10 CHF" for the rest, "4.10" with none. */
    fun money(value: Double, currency: String): String = Money.format(value, currency)

    /** The risk guard's headline: "Today's loss limit £4.10 of £9.58". */
    fun lossLimitLine(used: Double, limit: Double, currency: String): String =
        "Today's loss limit ${money(used, currency)} of ${money(limit, currency)}"

    /** The next high-impact release as one line, and whether it is close enough to warn. */
    data class NextNews(val text: String, val soon: Boolean)

    /**
     * "US CPI in 12 min" for the nearest high-impact release still to come,
     * timed from its release time against [nowMs] so the minutes stay right
     * between calendar reads. [soon] within 30 minutes. Null with none left.
     */
    fun nextNews(events: List<CalendarReading>, nowMs: Long): NextNews? {
        val next = events
            .filter { !it.released && it.importance.equals("high", ignoreCase = true) && it.timestamp > 0 }
            .map { it to ((it.timestamp * 1000).toLong() - nowMs) }
            .filter { it.second > 0 }
            .minByOrNull { it.second } ?: return null
        val (e, ms) = next
        val region = REGIONS[e.currency.trim().uppercase()] ?: e.currency.trim().uppercase()
        val name = e.name.trim()
        val what = if (region.isEmpty() || name.startsWith(region, ignoreCase = true)) name else "$region $name"
        return NextNews("$what ${inTime(ms)}", ms <= 30 * 60_000L)
    }

    /** "in 12 min", "in 3 h", "in 2 d": how far ahead, short enough for one line. */
    fun inTime(ms: Long): String {
        val min = (ms + 59_999) / 60_000
        return when { min < 60 -> "in ${maxOf(1, min)} min"; min < 1440 -> "in ${min / 60} h"; else -> "in ${min / 1440} d" }
    }

    private val REGIONS = mapOf(
        "USD" to "US", "GBP" to "UK", "EUR" to "EU", "JPY" to "Japan", "CAD" to "Canada", "AUD" to "Australia",
        "NZD" to "NZ", "CHF" to "Swiss", "CNY" to "China",
    )

    /**
     * A live session's countdown: "Live now" while it runs, "Starts in 2 d 4 h"
     * beyond a day, "Starts in 03:12:09" inside one, "Ended" after.
     */
    fun countdown(msLeft: Long, durationMs: Long): String {
        if (msLeft <= 0) return if (-msLeft < durationMs) "Live now" else "Ended"
        val s = msLeft / 1000
        val d = s / 86_400
        val h = (s % 86_400) / 3600
        val m = (s % 3600) / 60
        val sec = s % 60
        return if (d > 0) "Starts in $d d $h h" else "Starts in " + String.format(java.util.Locale.UK, "%02d:%02d:%02d", h, m, sec)
    }

    /** The high-impact releases still to come, nearest first. */
    fun upcomingHigh(events: List<CalendarReading>): List<CalendarReading> =
        events.filter { NewsFilter.isUpcoming(it) && it.importance.equals("high", ignoreCase = true) }.sortedBy { it.secondsAway }

    /** "All" then every currency those releases are in, alphabetically: the filter chips. */
    fun currencies(events: List<CalendarReading>): List<String> =
        listOf(ALL) + events.map { it.currency.trim().uppercase() }.filter { it.isNotEmpty() }.distinct().sorted()

    /** The releases for one currency chip ([ALL] keeps every one), at most [limit]. */
    fun forCurrency(events: List<CalendarReading>, currency: String, limit: Int): List<CalendarReading> =
        events.filter { currency == ALL || it.currency.trim().equals(currency, ignoreCase = true) }.take(limit)

    /** "in 45m", "in 3h", "in 2d": how far away an upcoming release is. */
    fun away(secondsAway: Long): String = when {
        secondsAway < 3600 -> "in ${maxOf(1, secondsAway / 60)}m"
        secondsAway < 86_400 -> "in ${secondsAway / 3600}h"
        else -> "in ${secondsAway / 86_400}d"
    }

    const val ALL = "All"
}
