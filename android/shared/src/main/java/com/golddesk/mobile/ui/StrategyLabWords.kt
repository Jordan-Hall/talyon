package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.LocalStrategies
import com.golddesk.mobile.data.RunMode
import com.golddesk.mobile.data.Session
import com.golddesk.mobile.data.StopMode
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyStats
import com.golddesk.mobile.data.TargetMode
import java.util.Locale

/**
 * What the Strategy lab says, kept apart from how it draws so the
 * words are tested. One list: the Talyon presets and your own strategies,
 * each once.
 */
object StrategyLabWords {
    /** Shown while the phone's engine has not sent the account's strategies yet. */
    const val WAITING = "Waiting for the engine to send your strategies. The ready-made ones below can be read now."

    /** Why the engine has not answered yet, in plain words (never a raw exception). */
    fun engineWaiting(e: Throwable): String = when {
        e is java.net.ConnectException -> "The engine is still starting, or cannot be reached yet."
        e is java.net.SocketTimeoutException -> "The engine is busy and did not answer in time. Trying again."
        e is com.golddesk.mobile.data.CoreError -> "The engine is not ready yet (${e.error.replace('_', ' ')}). Trying again."
        else -> "The engine did not answer yet. Trying again every few seconds."
    }

    /** One strategy in the list. [preset] is set for the Talyon ones; [strategy] is null for a preset never switched on here. */
    data class Row(
        val id: String,
        val name: String,
        val symbols: List<String>,
        val timeframe: String,
        val on: Boolean,
        val preset: LocalStrategies.Preset?,
        val strategy: Strategy?,
        val stats: StrategyStats?,
    ) {
        /** Testing found no edge (gold): the small amber badge. */
        val unproven: Boolean get() = preset?.proven == false
        val own: Boolean get() = preset == null
        /** The id of the strategy this is a session copy of; empty for an original. */
        val splitFrom: String get() = strategy?.splitFrom.orEmpty()
        /** Auto, Alert or Off: what it does when its setup appears. */
        val mode: RunMode get() = when { !on -> RunMode.OFF; strategy?.alert == true -> RunMode.ALERT; else -> RunMode.AUTO }
    }

    /**
     * The presets first (always shown, merged with their saved entry), then
     * your own, each id once. The engine's list holds the presets too, which
     * is why the old screen showed them twice.
     */
    fun rows(strategies: List<Strategy>, stats: Map<String, StrategyStats> = emptyMap(), hidden: Set<String> = emptySet()): List<Row> {
        // A removed built-in that is somehow running (settings synced from
        // another device) is shown: nothing trades out of sight.
        val presets = LocalStrategies.Preset.values().filter { it.id !in hidden || LocalStrategies.isOn(it, strategies) }.map { p ->
            val s = strategies.firstOrNull { it.id == p.id }
            Row(p.id, p.title, s?.symbols?.takeIf { it.isNotEmpty() } ?: listOf(p.market), s?.timeframe ?: "H1",
                LocalStrategies.isOn(p, strategies), p, s, stats[p.id])
        }
        val taken = presets.map { it.id }.toMutableSet()
        val own = strategies.filter { taken.add(it.id) }.map { s ->
            Row(s.id, s.name, s.symbols, s.timeframe, s.enabled, null, s, stats[s.id])
        }
        return presets + own
    }

    /** What removing a row is called and what it does: a built-in leaves the list and can come back; one of your own is deleted. */
    data class RemoveWords(val action: String, val title: String, val body: String, val confirm: String)

    fun removeWords(row: Row): RemoveWords = if (row.preset != null) RemoveWords(
        "Remove…", "Remove ${row.name}?",
        "It stops and leaves this list, and any changes you made to it are dropped. Trades it already placed stay open with their stop and target. " +
            "You can add it back, switched off, under Removed strategies.",
        "Remove strategy",
    ) else RemoveWords(
        "Delete…", "Delete ${row.name}?",
        "It stops and is removed from this account. Trades it already placed stay open with their stop and target.",
        "Delete strategy",
    )

    /** The built-in strategies the owner removed from the list, offered again to add. */
    fun removedPresets(hidden: Set<String>): List<LocalStrategies.Preset> =
        LocalStrategies.Preset.values().filter { it.id in hidden }

    enum class Tone { OK, OFF, CAUTION }

    /** The status mark and word: shape and word, never colour alone. */
    data class Status(val shape: String, val word: String, val tone: Tone) {
        val text: String get() = "$shape $word"
    }

    fun status(on: Boolean, armed: Boolean, stats: StrategyStats?, alert: Boolean = false): Status = when {
        // Switched off by the engine because its live order flow stopped.
        !on && notice(stats) != null -> Status("▲", if (stats?.liveFlow == "live") "Off · live order flow is back" else "Off · no live order flow", Tone.CAUTION)
        !on -> Status("○", "Off", Tone.OFF)
        stats?.liveFlow == "starting" || stats?.blocked == LIVE_FLOW_WAITING -> Status("▲", "On · waiting for live order flow", Tone.CAUTION)
        alert -> Status("◆", "Alert · tells you, places nothing itself", Tone.OK)
        !armed -> Status("▲", "On, but the account is disarmed", Tone.CAUTION)
        stats?.blocked == "Unproven" -> Status("▲", "Held by the quality gate", Tone.CAUTION)
        (stats?.open ?: 0) > 0 -> Status("●", "Running · ${stats!!.open} open", Tone.OK)
        else -> Status("●", "Waiting for a signal", Tone.OK)
    }

    /** One labelled amount: "Open ▼ −78.12 GBP". */
    data class Amount(val label: String, val value: Double, val currency: String) {
        val text: String get() = "$label ${moneyWords(value, currency)}"
    }

    /**
     * The row's results, kept apart so they never contradict: what is open
     * now (floating) and what closed today. The 30-day record is on the detail.
     */
    fun rowAmounts(stats: StrategyStats?, currency: String): List<Amount> {
        val r = stats ?: return emptyList()
        return buildList {
            if (r.open > 0) add(Amount("Open", r.floating, currency))
            if (kotlin.math.abs(r.realisedToday) >= 0.005) add(Amount("Closed today", r.realisedToday, currency))
        }
    }

    /** "1 of 3 won" over the last 30 days, or null with nothing closed. */
    fun record(stats: StrategyStats?): String? {
        val r = stats ?: return null
        if (r.closed <= 0) return null
        return "${r.wins} of ${r.closed} won"
    }

    /** "Bitcoin · H1" (the market's name from [label]). */
    fun where(row: Row, label: (String) -> String = { it }): String {
        val markets = if (row.symbols.isEmpty()) "Every market" else row.symbols.joinToString(" / ", transform = label)
        return "$markets · ${row.timeframe}"
    }

    // ---- the detail screen's collapsed sections: one line each -----------------

    fun riskLine(riskPct: Double): String = "${pct(riskPct)} of equity per trade"

    fun stopWords(stop: StopMode): String = when (stop.mode) {
        "atr" -> "Stop ${num(stop.multiple ?: 1.5)}× ATR"
        "pips" -> "Stop ${num(stop.pips ?: 20.0)} pips"
        "swing" -> "Stop beyond the last swing"
        "level" -> "Stop beyond the nearest level"
        "structure_break" -> "Stop beyond the swing before the break"
        // last_swing: the signal's own anchor, the signal candle's high or low (a failed break's failed extreme)
        else -> if ((stop.padAtr ?: 0.0) > 0) "Stop behind the signal candle" else "Stop at the signal candle"
    }

    /** As above; a failed break's signal anchor is the high or low that failed. */
    fun stopWords(stop: StopMode, entry: com.golddesk.mobile.data.Entry?): String =
        if (entry?.kind == "failed_break" && stop.mode == "last_swing") "Stop beyond the failed high or low"
        else if (entry?.kind == "level_cluster" && stop.mode == "last_swing") "Stop beyond the cluster"
        else if (entry?.kind == "order_block" && stop.mode == "last_swing") "Stop beyond the order block"
        else if (entry?.kind == "double_pattern" && stop.mode == "last_swing") "Stop beyond the pattern's tops"
        else stopWords(stop)

    /** "target 2R" or "target at the next level, at least 1R away". */
    fun targetWords(tpR: Double, target: TargetMode?): String = when (target?.mode) {
        null -> targetWords(tpR)
        "next_level" -> "target at the next level, at least ${num(target.minR ?: 1.0)}R away"
        else -> targetWords(target.r ?: 2.0)
    }

    fun targetWords(tpR: Double): String = if (tpR > 0) "target ${num(tpR)}R" else "target ${num(com.golddesk.mobile.data.StrategyBuilder.FALLBACK_TARGET_R)}R"

    /** As above, and a failed break with no target of its own aims into the range it broke. */
    fun targetWords(tpR: Double, target: TargetMode?, entry: com.golddesk.mobile.data.Entry?): String {
        if (target == null && tpR <= 0 && entry?.kind == "vwap" && entry.mode == "fade") return "target VWAP"
        if (target == null && tpR <= 0 && entry?.kind == "double_pattern") return if (entry.way == "second_top") "target the middle line" else "target the pattern's height"
        if (target == null && entry?.kind == "level_cluster") return if (entry.aim == "next_line") "target the next line" else "target the next cluster, else the next line"
        if (target == null && entry?.kind == "failed_break") {
            val periods = entry.periods ?: listOf("week")
            val range = when (periods.singleOrNull()) { "day" -> "yesterday's range"; "week" -> "last week's range"; "month" -> "last month's range"; else -> "the broken range" }
            return if (entry.aim == "mid") "target the middle of $range" else "target the other end of $range"
        }
        return targetWords(tpR, target)
    }

    /** "Stop 1.5× ATR · target 3R · hourly-trend exit on". */
    fun exitsLine(s: Strategy?, preset: LocalStrategies.Preset?): String {
        val stop = if (preset != null) StopMode("atr", padAtr = null, multiple = preset.stopAtr) else s?.stop ?: StopMode()
        val base = "${stopWords(stop)} · ${targetWords(s?.tpR ?: 3.0)}"
        return if (preset != null) base + if (LocalStrategies.h1AgainstOn(preset, s)) " · hourly-trend exit on" else " · hourly-trend exit off" else base
    }

    private val DAYS = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")

    /** "Any hour, every day" / "07:00–16:00 broker time, Mon–Fri". */
    fun hoursLine(s: Session): String {
        s.ukHours?.let { return com.golddesk.mobile.data.HoursGrid.line(it) }
        val days = (0 until 7).map { s.days.getOrElse(it) { true } }
        val dayWords = when {
            days.all { it } || days.none { it } -> "every day"
            days == listOf(true, true, true, true, true, false, false) -> "Mon–Fri"
            else -> DAYS.filterIndexed { i, _ -> days[i] }.joinToString(", ")
        }
        if (s.startMinute == s.endMinute) return "Any hour, $dayWords"
        fun hm(m: Int) = String.format(Locale.UK, "%02d:%02d", (m / 60) % 24, m % 60)
        return "${hm(s.startMinute)}–${hm(s.endMinute)} broker time, $dayWords"
    }

    /** "1 trade at a time · waits 3 candles after one · no daily loss stop". */
    fun limitsLine(s: Strategy, currency: String): String {
        val at = if (s.maxPositions == 1) "1 trade at a time" else "${s.maxPositions} trades at a time"
        val wait = when (s.cooldownBars) { 0 -> "no wait after a trade"; 1 -> "waits 1 candle after a trade"; else -> "waits ${s.cooldownBars} candles after a trade" }
        val stop = if (s.dailyLossStop > 0) "stops for the day after losing ${Money.format(s.dailyLossStop, currency)}" else "no daily loss stop"
        return "$at · $wait · $stop"
    }

    // ---- turning one on -------------------------------------------------------

    /** The confirming sheet's title and lines before a strategy trades real money. */
    data class TurnOn(val title: String, val lines: List<String>, val warning: String?)

    fun turnOn(row: Row, armed: Boolean): TurnOn = TurnOn(
        title = "${row.name} on Auto?",
        lines = listOfNotNull(
            "It places real trades on this account by itself, on every closed ${row.timeframe} candle, with its stop and target at the broker.",
            "It stays inside the account's risk cap and daily loss limit.",
            if (!armed) "The account is disarmed: nothing trades until you arm it on the Account page." else null,
            if (row.preset != null) "Its posts in the ${row.preset.title} channel show here for information only, so nothing is placed twice." else null,
        ),
        warning = if (row.unproven) "Unverified edge: out-of-sample testing found this loses or breaks even." else null,
    )

    // ---- Test it ----------------------------------------------------------------

    data class Verdict(val tone: Tone, val headline: String, val detail: String)

    /** The plain verdict on a replay: gross R on past candles, so it never claims more than that. */
    fun verdict(b: Backtest): Verdict = when {
        b.trades == 0 && b.signals == 0 -> Verdict(Tone.CAUTION, "No trades in this history",
            "No signals in ${b.bars} candles of ${b.symbol} ${b.timeframe}. Try a shorter look-back, another timeframe or another entry.")
        b.trades == 0 -> Verdict(Tone.CAUTION, "Signals came, none were taken",
            "${b.signals} signals, all skipped: ${skipped(b)}.")
        b.trades < 20 -> Verdict(Tone.CAUTION, "Too few trades to judge",
            "${b.trades} trades cannot tell luck from an edge. Treat it as untested.")
        b.totalR <= 0 -> Verdict(Tone.CAUTION, "Lost over this history",
            "${r(b.totalR)} over ${b.trades} trades, after costs. Don't turn this on.")
        else -> Verdict(Tone.OK, "Made money on past candles, after costs",
            "${r(b.totalR)} over ${b.trades} trades, after ${costsCharged(b)}. Still not proof: real fills and your broker's costs can differ.")
    }

    /** What the replay charged, in words: "an assumed spread, slippage and swap (▼ −0.40R)". */
    fun costsCharged(b: Backtest): String {
        val c = b.costs ?: return "an assumed spread and slippage"
        val parts = mutableListOf("an assumed spread", "slippage", "swap")
        if (c.commissionPerLotSide > 0) parts += "commission"
        val charged = b.swapR - b.commissionR
        val list = parts.dropLast(1).joinToString(", ") + " and " + parts.last()
        return if (kotlin.math.abs(charged) >= 0.005) "$list (${BacktestWords.r(charged)})" else list
    }

    /** "45%" of the trades won, or "—" with none. */
    fun winRate(b: Backtest): String = if (b.trades > 0) "${Math.round(b.wins * 100.0 / b.trades)}%" else "—"

    fun r(v: Double): String = signed(v) + "R"

    fun worstRun(b: Backtest): String = if (b.maxDrawdownR > 0) Glyph.MINUS + String.format(Locale.UK, "%.2fR", b.maxDrawdownR) else "0R"

    fun skipped(b: Backtest): String = b.blocked.entries.sortedByDescending { it.value }.joinToString(", ") { "${humanBlock(it.key)} (${it.value})" }

    /** The engine's own sentence while the live record is shorter than the order-flow check. */
    const val LIVE_FLOW_WAITING = "Waiting for enough live order flow to cover its check."

    /** Why the engine switched it off (no live order flow), or that it may be switched on again. */
    fun notice(stats: StrategyStats?): String? = stats?.notice?.trim()?.takeIf { it.isNotEmpty() }

    fun humanBlock(code: String): String = when (code) {
        "OutOfSession" -> "outside its hours"
        "MaxPositions" -> "already at its position limit"
        "Cooldown" -> "still waiting after a trade"
        "DailyLossStop" -> "stopped for the day"
        "DailyTargetReached" -> "the day's target reached"
        "NoStop" -> "no valid stop"
        "Unaffordable" -> "risk too small for the minimum lot"
        "Disabled" -> "switched off"
        "SpreadTooWide" -> "spread too wide for the stop"
        "HistoryGap" -> "an hour missing from its history"
        "Unproven" -> "held by the quality gate"
        "NoStructure" -> "no swing or level to put the stop beyond"
        "StopOutsideBand" -> "the stop at structure was too near or too far"
        "NoTarget" -> "no level far enough away for the target"
        else -> code
    }

    /** "1%", "0.5%", "0.25%". */
    fun pct(v: Double): String = num(v) + "%"

    fun num(v: Double): String =
        if (v == Math.floor(v) && kotlin.math.abs(v) < 1e9) v.toLong().toString()
        else String.format(Locale.UK, "%.2f", v).trimEnd('0').trimEnd('.')
}
