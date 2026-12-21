package com.golddesk.mobile.data

import com.golddesk.mobile.chart.Timeframes
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.util.UUID

/**
 * Making a strategy of your own, one question at a time: market, timeframe,
 * an entry from a template, stop and target, risk. Every template is an entry
 * gd-core already runs (rules/strategy.rs and research/setups.rs), and its
 * knobs are the engine's own parameters with the engine's own limits, so a
 * strategy saved from here is never one the engine quietly skips.
 *
 * The React Native app sends a [Draft] as JSON and the host builds the
 * strategy with the same [toStrategy], so both apps make the same thing.
 */
object StrategyBuilder {
    /** The timeframes a strategy runs on: gd-core's `Timeframe::ALL`. A chart-only timeframe (M90, H2…) never runs one. */
    val TIMEFRAMES: List<String> = Timeframes.CORE

    /** A picture for each template's card. */
    enum class Picture { BREAKOUT, PULLBACK, RANGE, SWEEP, GAP, SESSION, STRUCTURE, LEVEL, TRENDLINE, FAILED_BREAK, CLUSTER, VWAP, ORDER_BLOCK, DOUBLE, CROSS }

    /**
     * One simple setting on a template: a number with the engine's limits, a
     * switch (1 on, 0 off), or one of a few [choices] (value and its words).
     */
    data class Knob(
        val key: String,
        val label: String,
        val default: Double,
        val min: Double = 0.0,
        val max: Double = 1.0,
        val decimals: Int = 0,
        val switch: Boolean = false,
        val hint: String = "",
        val choices: List<Pair<Double, String>> = emptyList(),
    )

    /** The moving averages cross: an average is "sma" (0, Simple) or "ema" (1, Exponential). */
    private val AVERAGE_CHOICES = listOf(0.0 to "Simple", 1.0 to "Exponential")
    private fun averageOf(v: Double?): String = if ((v ?: 1.0) >= 0.5) "ema" else "sma"
    private fun averageValue(ma: String?): Double = if (ma == "sma") 0.0 else 1.0

    /** Why the moving averages cross's settings in [v] would be refused (ma_cross.rs `validate`); null when fine. */
    private fun crossProblem(v: (String) -> Double): String? = when {
        v("ma_slow") <= v("ma_fast") -> "The slow average needs more candles than the fast one"
        v("take_buys") < 0.5 && v("take_sells") < 0.5 -> "Take buys, sells or both on the moving averages cross"
        else -> null
    }

    /** The value of [key] in [values], or the template's default for it. */
    fun valueOf(t: Template, values: Map<String, Double>): (String) -> Double =
        { key -> values[key] ?: t.knobs.firstOrNull { it.key == key }?.default ?: 0.0 }

    /**
     * The lowest and highest [k] may be stepped to now, given the template's
     * other values in [value], so the stepper cannot reach a combination the
     * engine refuses: on the moving averages cross the fast average stays
     * below the slow one (ma_cross.rs `validate`).
     */
    fun knobLimits(templateId: String, k: Knob, value: (String) -> Double): Pair<Double, Double> = when {
        templateId == "ma_cross" && k.key == "ma_fast" -> k.min to minOf(k.max, value("ma_slow") - 1)
        templateId == "ma_cross" && k.key == "ma_slow" -> maxOf(k.min, value("ma_fast") + 1) to k.max
        // The slow average stays longer than the fast one (setups.rs `validate`).
        templateId in FAST_SLOW && k.key == "fast" -> k.min to minOf(k.max, value("slow") - 1)
        templateId in FAST_SLOW && k.key == "slow" -> maxOf(k.min, value("fast") + 1) to k.max
        // The squeeze reads its band length and the narrowest-of look back together: at most 300 candles.
        templateId == "bollinger_squeeze" && k.key == "lookback" -> k.min to minOf(k.max, SQUEEZE_CANDLES - value("squeeze_bars"))
        templateId == "bollinger_squeeze" && k.key == "squeeze_bars" -> k.min to minOf(k.max, SQUEEZE_CANDLES - value("lookback"))
        // The opening range ends by midnight.
        templateId == "opening_range" && k.key == "session_range_minutes" -> k.min to minOf(k.max, 1440 - openMinute(value))
        templateId == "opening_range" && k.key == "open_hour" ->
            k.min to minOf(k.max, Math.floorDiv((1440 - value("session_range_minutes") - value("open_minute")).toInt(), 60).toDouble())
        else -> k.min to k.max
    }

    /** Templates whose fast average must stay below their slow one. */
    private val FAST_SLOW = setOf("pullback", "inside_bar")
    /** The most the squeeze's band length and narrowest-of look back add up to (setups.rs `bars_needed` ≤ 300, less the 2 it adds). */
    private const val SQUEEZE_CANDLES = 298.0
    /** The opening range's start, in minutes after midnight on its clock. */
    private fun openMinute(v: (String) -> Double): Double = v("open_hour") * 60 + v("open_minute")
    /** The clocks an opening range may follow (rulebook.rs `Zone`): its value is the index here. */
    private val ZONES = listOf("fixed", "london", "new_york")

    /**
     * Why the settings in [v] of template [id] on timeframe [tf] would be
     * refused, or would never trade; null when fine. The engine's own limits
     * (setups.rs `Model::validate`), plus the opening range's: it needs whole
     * candles from its start to its end, or it never fires.
     */
    private fun setupProblem(id: String, v: (String) -> Double, tf: String): String? {
        when (id) {
            "pullback", "inside_bar" -> if (v("slow") <= v("fast")) return "The slow average needs more candles than the fast one"
            "bollinger_squeeze" -> if (v("lookback") + v("squeeze_bars") > SQUEEZE_CANDLES)
                return "Band length plus \"Narrowest of the last\": at most ${SQUEEZE_CANDLES.toInt()} candles together"
            "opening_range" -> {
                val start = openMinute(v).toInt()
                val range = v("session_range_minutes").toInt()
                if (range > 1440 - start) return "The range must end by midnight"
                val candle = ((TF_SECONDS[tf] ?: 0L) / 60).toInt()
                if (candle <= 0 || candle > 60) return "An opening range needs candles of an hour or shorter (M1 to H1)"
                if (range % candle != 0) return "Range length: a whole number of $tf candles ($candle minutes each)"
                if (start % candle != 0) return "The range must start where a $tf candle starts"
            }
        }
        return null
    }

    /** Why the switch [k] cannot be turned off now, in place of its hint; null when it can. The cross keeps at least one side on. */
    fun switchLock(templateId: String, k: Knob, value: (String) -> Double): String? {
        if (templateId != "ma_cross" || value(k.key) < 0.5) return null
        return when {
            k.key == "take_buys" && value("take_sells") < 0.5 -> "Turn on sells first: the cross takes buys, sells or both."
            k.key == "take_sells" && value("take_buys") < 0.5 -> "Turn on buys first: the cross takes buys, sells or both."
            else -> null
        }
    }

    data class Template(
        val id: String,
        val title: String,
        /** One line: what it waits for. */
        val line: String,
        val picture: Picture,
        val knobs: List<Knob>,
        val stop: StopMode,
        val tpR: Double,
    )

    private val htf = Knob("higher_timeframe_trend", "Only with the bigger trend", 0.0, switch = true,
        hint = "Trades only the way the trend runs on a timeframe four times longer.")
    private val bias = Knob("with_bias_only", "Only with the market bias", 1.0, switch = true,
        hint = "Skips a trade against the bias the chart's markup reads.")
    private fun lookback(label: String, default: Double = 20.0) = Knob("lookback", label, default, 3.0, 200.0)

    /**
     * Entries that held up on no market and timeframe they were tested on
     * (docs/research/strategy-library.md). Not offered for something new; a
     * strategy already using one still opens, edits and runs.
     */
    private val NOT_OFFERED = setOf("vwap_pullback", "sweep")

    /** The entries to choose from, with [current] kept when a saved strategy uses it. */
    fun offered(current: String? = null, timeframe: String? = null, markets: List<String>? = null): List<Template> = TEMPLATES.filter {
        it.id == current || (it.id !in NOT_OFFERED && (timeframe == null || markets == null || fits(it.id, timeframe, markets)))
    }

    private val SMT_PEERS = listOf("USDJPY", "GBPUSD", "USDCAD", "GBPJPY", "DXY")
    private val SMT_PEER_CHOICES = SMT_PEERS.mapIndexed { idx, s -> idx.toDouble() to s }

    val TEMPLATES: List<Template> = listOf(
        Template("breakout", "Breakout", "Buys a close above the last N candles' high; sells a close below their low.",
            Picture.BREAKOUT, listOf(lookback("Candles to look back"), htf, Knob("long_only", "Buy only", 0.0, switch = true)), StopMode("atr", padAtr = null, multiple = 1.5), 2.0),
        Template("pullback", "Pullback in a trend", "In an up-trend, buys the candle that dips to the fast average and closes back above it. Sells the mirror.",
            Picture.PULLBACK, listOf(Knob("fast", "Fast average (candles)", 12.0, 2.0, 100.0), Knob("slow", "Slow average (candles)", 48.0, 3.0, 250.0), htf),
            StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("rsi_pullback", "Sharp dip in a trend", "Above the trend average, buys when the short RSI drops under a low level. Below it, sells when RSI rises over the mirror level.",
            Picture.PULLBACK, listOf(
                // The engine's fast average is 12, and its trend average must be longer.
                Knob("slow", "Trend average (candles)", 200.0, 13.0, 250.0),
                Knob("rsi_period", "RSI length (candles)", 2.0, 2.0, 50.0),
                Knob("rsi_level", "Buy when RSI is under", 10.0, 1.0, 49.0, hint = "Sells when RSI is over 100 minus this."),
                Knob("long_only", "Buy only", 0.0, switch = true),
            ), StopMode("atr", padAtr = null, multiple = 3.0), FALLBACK_TARGET_R),
        Template("bollinger_squeeze", "Squeeze breakout", "When the bands around the average are the narrowest in a long while, it trades the first close outside them.",
            Picture.BREAKOUT, listOf(
                Knob("lookback", "Band length (candles)", 20.0, 3.0, 200.0),
                Knob("band_sd", "Band width (deviations)", 2.0, 0.5, 4.0, decimals = 1),
                Knob("squeeze_bars", "Narrowest of the last (candles)", 120.0, 10.0, 250.0),
            ), StopMode("last_swing", padAtr = 0.1), 2.0),
        Template("inside_bar", "Inside bar breakout", "A candle inside the one before it is a pause: it trades the close beyond the bigger candle, the way the trend points.",
            Picture.BREAKOUT, listOf(Knob("fast", "Fast average (candles)", 20.0, 2.0, 100.0), Knob("slow", "Slow average (candles)", 50.0, 3.0, 250.0)),
            StopMode("last_swing", padAtr = 0.1), 2.0),
        Template("three_closes", "Three closes against the trend", "Above the trend average, buys after three lower closes in a row. Below it, sells after three higher closes, unless set to buy only.",
            Picture.PULLBACK, listOf(
                Knob("slow", "Trend average (candles)", 200.0, 4.0, 250.0),
                Knob("long_only", "Buy only", 0.0, switch = true),
            ), StopMode("atr", padAtr = null, multiple = 2.5), 2.0),
        Template("turn_of_month", "Turn of the month", "On daily index candles, buys the close of the month's last trading day while above the long average, and holds into the new month.",
            Picture.PULLBACK, listOf(Knob("slow", "Buy only above the average of (days)", 200.0, 13.0, 250.0)),
            StopMode("atr", padAtr = null, multiple = 3.0), 3.0),
        Template("ibs_reversion", "Close near the low", "On daily index candles, buys a close in the bottom fifth of the day's range while above the long average.",
            Picture.PULLBACK, listOf(Knob("slow", "Buy only above the average of (days)", 200.0, 13.0, 250.0)),
            StopMode("atr", padAtr = null, multiple = 3.0), 3.0),
        Template("range", "Bounce in a range", "In a sideways market, buys a rejection of the range low and sells one of the range high.",
            Picture.RANGE, listOf(lookback("Range length (candles)"), htf), StopMode("last_swing", padAtr = 0.25), 1.5),
        Template("sweep", "Sweep and reclaim", "Price pokes past the recent high or low, then closes back inside, with the trend.",
            Picture.SWEEP, listOf(lookback("Candles to look back"), htf), StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("gap", "Return to a gap", "Waits for price to come back into a fair-value gap and turn from it.",
            Picture.GAP, listOf(Knob("min_gap_atr", "Smallest gap (× ATR)", 0.15, 0.0, 2.0, decimals = 2), htf), StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("session", "Session range retest", "Marks the range of a session's first candles, then trades a break and retest of it.",
            Picture.SESSION, listOf(Knob("session_hour", "Session opens (UTC hour)", 7.0, 0.0, 23.0), Knob("session_range_minutes", "Range length (minutes)", 60.0, 5.0, 480.0)),
            StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("opening_range", "Opening range breakout", "The first minutes after a market opens set a range: it trades the first close beyond it that day.",
            Picture.SESSION, listOf(
                Knob("open_hour", "Opens at (hour)", 8.0, 0.0, 23.0),
                Knob("open_minute", "Minutes past the hour", 0.0, 0.0, 45.0, choices = listOf(0.0 to ":00", 15.0 to ":15", 30.0 to ":30", 45.0 to ":45")),
                Knob("clock", "On the clock of", 1.0, 0.0, 2.0, choices = listOf(0.0 to "UTC", 1.0 to "London", 2.0 to "New York")),
                Knob("session_range_minutes", "Range length (minutes)", 60.0, 5.0, 480.0, hint = "A whole number of candles."),
            ), StopMode("last_swing", padAtr = 0.1), 1.5),
        Template("structure", "Break of structure", "Trades the close that breaks the last swing high or low.",
            Picture.STRUCTURE, listOf(Knob("choch", "Count a change of character too", 1.0, switch = true, hint = "A break against the trend as well as with it."), bias),
            StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("level", "Bounce off a level", "Trades a rejection of a support or resistance level price has respected before.",
            Picture.LEVEL, listOf(Knob("min_touches", "Touches the level needs", 2.0, 1.0, 20.0), bias), StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("trendline", "Trend line break", "Trades a close through a trend line the chart's markup drew.",
            Picture.TRENDLINE, listOf(Knob("min_score", "Line quality (0 to 1)", 0.5, 0.0, 1.0, decimals = 2), bias), StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("failed_break", "Failed break of a level", "Yesterday's, last week's or last month's high or low breaks, the next candle fails to carry on, and it trades back into that range.",
            Picture.FAILED_BREAK, listOf(
                Knob("use_day", "Yesterday's high and low", 0.0, switch = true, hint = "The previous trading day, never the day still running."),
                Knob("use_week", "Last week's high and low", 1.0, switch = true, hint = "The previous Monday to Friday, never a rolling seven days."),
                Knob("use_month", "Last month's high and low", 0.0, switch = true, hint = "The whole previous calendar month."),
                Knob("aim_opposite", "Aim for the other end of the range", 1.0, switch = true, hint = "Off aims for the middle (50%) of the range instead."),
            ), StopMode("last_swing", padAtr = 0.1), 0.0),
        Template("level_cluster", "Level cluster reversal", "Where yesterday's, last week's and last month's levels bunch together, it trades the turn when price reaches the cluster and is pushed back.",
            Picture.CLUSTER, listOf(
                Knob("lc_day", "Yesterday's high and low", 1.0, switch = true, hint = "The previous trading day, never the day still running."),
                Knob("lc_day_mid", "Yesterday's 50%", 1.0, switch = true),
                Knob("lc_week", "Last week's high and low", 1.0, switch = true, hint = "The previous Monday to Friday."),
                Knob("lc_week_mid", "Last week's 50%", 0.0, switch = true),
                Knob("lc_month", "Last month's high and low", 1.0, switch = true, hint = "The whole previous calendar month."),
                Knob("lc_month_mid", "Last month's 50%", 1.0, switch = true),
                Knob("width_atr", "Lines this close are one cluster (× ATR)", 0.5, 0.05, 5.0, decimals = 2),
                Knob("min_lines", "Lines needed for a cluster", 2.0, 2.0, 9.0),
                Knob("aim_cluster", "Aim for the next cluster", 1.0, switch = true, hint = "Off aims for the next single line instead."),
            ), StopMode("last_swing", padAtr = 0.1), 0.0),
        Template("vwap_pullback", "VWAP pullback", "In a day trending one side of VWAP, price dips back to it and closes away again: it joins the trend.",
            Picture.VWAP, listOf(
                Knob("vwap_week", "Weekly VWAP", 0.0, switch = true, hint = "Off uses today's VWAP, starting at the broker's midnight."),
                Knob("band", "Pull back to (deviations from VWAP)", 0.0, 0.0, 4.0, decimals = 1, hint = "0 is VWAP itself; 1 is the band one deviation on the trend's side."),
            ), StopMode("last_swing", padAtr = 0.1), 2.0),
        Template("vwap_fade", "VWAP band fade", "When price stretches to a band far from VWAP and turns, it trades back to VWAP.",
            Picture.VWAP, listOf(
                Knob("vwap_week", "Weekly VWAP", 0.0, switch = true, hint = "Off uses today's VWAP, starting at the broker's midnight."),
                Knob("band", "Band (deviations from VWAP)", 2.0, 1.0, 4.0, decimals = 1),
            ), StopMode("last_swing", padAtr = 0.1), 0.0),
        Template("order_block", "Order block retest", "After a break of structure, it trades price's return to the last opposite candle before the move.",
            Picture.ORDER_BLOCK, listOf(
                Knob("max_age", "Oldest block (candles)", 120.0, 5.0, 2000.0),
                Knob("pivot", "Swing size (candles each side)", 2.0, 1.0, 20.0),
                Knob("fresh", "First return only", 1.0, switch = true, hint = "Off also trades blocks price has already come back to once."),
            ), StopMode("last_swing", padAtr = 0.1), 2.0),
        Template("mw_second_top", "M and W: second top", "Two highs at about the same price: it sells as the second is rejected (a W buys the second low).",
            Picture.DOUBLE, mwKnobs, StopMode("last_swing", padAtr = 0.1), 0.0),
        Template("mw_break", "M and W: middle line break", "It sells the first close through the M's middle line, the low between its two tops (a W buys the mirror).",
            Picture.DOUBLE, mwKnobs, StopMode("last_swing", padAtr = 0.1), 0.0),
        Template("mw_retest", "M and W: middle line retest", "After the middle line breaks, it sells when price comes back to the line and is turned away.",
            Picture.DOUBLE, mwKnobs, StopMode("last_swing", padAtr = 0.1), 0.0),
        Template("ma_cross", "Moving averages cross", "Buys when the fast average closes above the slow one; sells when it closes below.",
            Picture.CROSS, listOf(
                Knob("ma_fast", "Fast average (candles)", 9.0, 1.0, 499.0),
                Knob("fast_ma", "Fast average", 1.0, choices = AVERAGE_CHOICES),
                Knob("ma_slow", "Slow average (candles)", 21.0, 2.0, 500.0, hint = "More candles than the fast average."),
                Knob("slow_ma", "Slow average", 1.0, choices = AVERAGE_CHOICES),
                Knob("take_buys", "Take buys", 1.0, switch = true, hint = "When the fast average crosses above the slow one."),
                Knob("take_sells", "Take sells", 1.0, switch = true, hint = "When the fast average crosses below the slow one."),
                bias.copy(default = 0.0),
            ), StopMode("last_swing", padAtr = 0.25), 2.0),
        Template("smt", "SMT divergence (FX & Gold)", "Compares correlated FX or Gold pairs for a failed sweep confirmed by a full engulfing candle at an H4 FVG.",
            Picture.SWEEP, listOf(
                Knob("smt_peer", "Correlated peer", 0.0, choices = SMT_PEER_CHOICES),
                Knob("smt_inverted", "Inverse correlation", 1.0, switch = true, hint = "On for inverse pairs like EUR/USD or Gold vs USD/JPY; off for EUR/USD vs GBP/USD."),
                lookback("Swing lookback (candles)", 20.0),
                Knob("smt_full_engulfing", "Full engulfing confirmation", 1.0, switch = true, hint = "Requires a close strictly beyond the prior candle's full high or low."),
                Knob("smt_two_swing", "Two-swing invalidation stop", 1.0, switch = true),
                Knob("smt_htf_irl", "Require higher-TF FVG (IRL)", 1.0, switch = true, hint = "Only enters when price touches an active 4× timeframe Fair Value Gap."),
            ), StopMode("last_swing", padAtr = 0.1), 2.0),
    )

    private val mwKnobs: List<Knob> get() = listOf(
        Knob("tolerance_atr", "Tops this close (× ATR)", 0.3, 0.05, 3.0, decimals = 2),
        Knob("depth_atr", "Tops this far above the line (× ATR)", 1.0, 0.2, 10.0, decimals = 1),
        Knob("lookback", "Second top within (candles)", 60.0, 10.0, 500.0),
    )
    private val MW_WAYS = mapOf("mw_second_top" to "second_top", "mw_break" to "break", "mw_retest" to "retest")

    /** The cluster's lines from its switches, in the engine's names. */
    private fun clusterLines(on: (String) -> Boolean): List<String> = buildList {
        if (on("lc_day")) { add("PDH"); add("PDL") }
        if (on("lc_day_mid")) add("PDM")
        if (on("lc_week")) { add("PWH"); add("PWL") }
        if (on("lc_week_mid")) add("PWM")
        if (on("lc_month")) { add("PMH"); add("PML") }
        if (on("lc_month_mid")) add("PMM")
    }

    /**
     * Trading with a bigger candle's trend: the entry candles find the setup
     * (the strategy's timeframe, e.g. M15) and the trend candles decide the
     * direction (e.g. H4). Kept as the engine's own check, the first
     * "ema_trend" (averages) or "htf_bias" (price structure) confirmation on a
     * longer timeframe, so the engine needs nothing new.
     */
    data class Trend(val how: String, val timeframe: String) {
        companion object { const val AVERAGES = "averages"; const val STRUCTURE = "structure" }
    }

    private val TF_SECONDS = mapOf("M1" to 60L, "M5" to 300L, "M15" to 900L, "M30" to 1800L, "H1" to 3600L, "H4" to 14400L, "D1" to 86400L)

    /** Trend charts [entryTf] may use: longer than it and a whole number of its candles. */
    fun trendTimeframes(entryTf: String): List<String> {
        val s = TF_SECONDS[entryTf] ?: return emptyList()
        return TIMEFRAMES.filter { val t = TF_SECONDS[it] ?: 0L; t > s && t % s == 0L }
    }

    /** How many entry candles make one trend candle (16 for M15 inside H4), or 0. */
    fun candlesInside(trendTf: String, entryTf: String): Int {
        val t = TF_SECONDS[trendTf] ?: return 0; val s = TF_SECONDS[entryTf] ?: return 0
        return if (t > s && t % s == 0L) (t / s).toInt() else 0
    }

    private fun isTrend(c: Confirmation, entryTf: String): Boolean =
        (c.kind == "ema_trend" || c.kind == "htf_bias") && !c.timeframe.isNullOrEmpty() && c.timeframe != entryTf

    fun trendOf(d: Draft): Trend? = d.confirmations.firstOrNull { isTrend(it, d.timeframe) }
        ?.let { Trend(if (it.kind == "ema_trend") Trend.AVERAGES else Trend.STRUCTURE, it.timeframe!!) }

    /** True for the confirmation that is [d]'s trend chart (shown on the first step, not among the checks). */
    fun isTrendOf(d: Draft, c: Confirmation): Boolean = isTrend(c, d.timeframe) && d.confirmations.firstOrNull { isTrend(it, d.timeframe) } === c

    /** [d] trading with [trend] (null: either way). Its averages keep their lengths when only the chart changes. */
    fun withTrend(d: Draft, trend: Trend?): Draft {
        val old = d.confirmations.firstOrNull { isTrend(it, d.timeframe) }
        val rest = d.confirmations.filter { it !== old }
        if (trend == null) return d.copy(confirmations = rest)
        val c = if (trend.how == Trend.AVERAGES)
            Confirmation("ema_trend", fast = old?.fast ?: 20, slow = old?.slow ?: 50, timeframe = trend.timeframe)
        else Confirmation("htf_bias", timeframe = trend.timeframe)
        return d.copy(confirmations = listOf(c) + rest)
    }

    /** [d] entering on [tf]: its trend chart stays, or moves up to the next bigger one when [tf] reaches it (goes with none bigger). */
    fun withEntryTimeframe(d: Draft, tf: String): Draft {
        val old = d.confirmations.firstOrNull { isTrend(it, d.timeframe) }
        val trend = trendOf(d)
        val moved = d.copy(timeframe = tf, confirmations = d.confirmations.filter { it !== old })
        if (trend == null || old == null) return moved
        val chart = if (trend.timeframe in trendTimeframes(tf)) trend.timeframe else trendTimeframes(tf).firstOrNull() ?: return moved
        return moved.copy(confirmations = listOf(old.copy(timeframe = chart)) + moved.confirmations)
    }

    /** Entries that aim at their own levels: only ever the main entry, never an extra trigger. */
    private val OWN_TARGET = setOf("failed_break", "level_cluster", "vwap_fade", "mw_second_top", "mw_break", "mw_retest")

    /** The failed break's periods from its switches, longest last. */
    private fun periodsOf(on: (String) -> Boolean): List<String> =
        listOf("use_day" to "day", "use_week" to "week", "use_month" to "month").filter { on(it.first) }.map { it.second }

    /**
     * Why "Stop the target short of a level" cannot be on for [d], or null
     * when it can: the target already goes to a level. The builder shows this
     * under the switch, greyed out, instead of letting the two meet at Save.
     */
    fun levelExitBlocked(d: Draft): String? = when {
        d.target?.mode == "next_level" -> "Off: the target already goes to the next level."
        d.template == "failed_break" && d.target == null -> "Off: a failed break already aims inside the range."
        d.template == "level_cluster" && d.target == null -> "Off: it already aims at the next cluster or line."
        else -> null
    }

    /**
     * [d] with any mix the engine refuses taken apart, so a change never
     * leaves the builder holding an invalid strategy: the level cap on the
     * exits goes off when the target already goes to a level, and a failed
     * break never sits among the extra triggers.
     */
    fun reconcile(d: Draft): Draft {
        var x = d
        if (levelExitBlocked(x) != null && x.exits?.targetAtLevel == true) {
            val e = x.exits!!.copy(targetAtLevel = false)
            x = x.copy(exits = if (e.anyOn) e else null)
        }
        if (x.triggers.any { it.template in OWN_TARGET }) x = x.copy(triggers = x.triggers.filter { it.template !in OWN_TARGET })
        // The entry chart moved up past the trend chart: the trend moves up with it (or goes, with nothing bigger).
        val stale = x.confirmations.firstOrNull { (it.kind == "ema_trend" || it.kind == "htf_bias") && !it.timeframe.isNullOrEmpty()
            && it.timeframe != x.timeframe && it.timeframe !in trendTimeframes(x.timeframe) }
        if (stale != null) {
            val up = trendTimeframes(x.timeframe).firstOrNull()
            x = x.copy(confirmations = if (up == null) x.confirmations.filter { it !== stale } else x.confirmations.map { if (it === stale) it.copy(timeframe = up) else it })
        }
        return x
    }

    /** The templates an extra trigger may use: a failed break aims at its own range, so it is only ever the main entry. */
    val TRIGGER_TEMPLATES: List<Template> get() = TEMPLATES.filter { it.id !in OWN_TARGET }

    /** The research setup behind each template that is one (research/setups.rs `Setup`). */
    private val SETUP = mapOf(
        "breakout" to "donchian_breakout", "pullback" to "trend_pullback", "range" to "range_reversion",
        "sweep" to "liquidity_sweep", "gap" to "fvg_retest", "session" to "session_retest",
        "rsi_pullback" to "rsi_pullback", "bollinger_squeeze" to "bollinger_squeeze", "inside_bar" to "inside_bar_breakout",
        "opening_range" to "session_breakout", "three_closes" to "consecutive_pullback",
        "turn_of_month" to "turn_of_month", "ibs_reversion" to "ibs_reversion",
    )

    /** Setups that buy only, on daily candles of the stock indices they were tested on (strategy.rs `daily_index_problem`). */
    val DAILY_INDEX = setOf("turn_of_month", "ibs_reversion")

    /** SP500, NAS100 or GER40 under any of their names, as gd-core `index_symbol`. */
    fun isIndex(symbol: String): Boolean {
        val s = symbol.trim().uppercase().filter { it.isLetterOrDigit() }
        return listOf("SP500", "US500", "SPX500", "NAS100", "US100", "USTEC", "GER40", "GER30").any { s.startsWith(it) }
    }

    /** True when template [id] may run on [timeframe] for [markets]: the daily index setups only on D1 with every market an index. */
    fun fits(id: String, timeframe: String, markets: List<String>): Boolean =
        id !in DAILY_INDEX || (timeframe == "D1" && markets.isNotEmpty() && markets.all(::isIndex))

    private fun dailyIndexProblem(id: String, tf: String, markets: List<String>): String? {
        if (id !in DAILY_INDEX) return null
        if (tf != "D1") return "This entry runs on daily (D1) candles only"
        if (markets.isEmpty() || !markets.all(::isIndex)) return "This entry runs on stock indices only (S&P 500, Nasdaq 100, DAX)"
        return null
    }

    fun template(id: String): Template? = TEMPLATES.firstOrNull { it.id == id }

    /** A strategy's checks before each entry (gd-core strategy.rs); 0 or false is off, the engine's default. */
    @Serializable
    data class EntryGuards(
        val spreadGuardK: Double = 0.0,
        val rolloverGuard: Boolean = false,
        val openGuardMinutes: Int = 0,
        val gapGuardAtr: Double = 0.0,
        val volTargetPct: Double = 0.0,
        val volMaxLeverage: Double = 0.0,
        val tickVolGuardK: Double = 0.0,
    ) {
        /** How many differ from off. */
        val changed: Int get() = listOf(spreadGuardK > 0, rolloverGuard, openGuardMinutes > 0, gapGuardAtr > 0, volTargetPct > 0, volMaxLeverage > 0, tickVolGuardK > 0).count { it }

        companion object {
            fun of(s: Strategy) = EntryGuards(s.spreadGuardK, s.rolloverGuard, s.openGuardMinutes, s.gapGuardAtr, s.volTargetPct, s.volMaxLeverage, s.tickVolGuardK)
        }
    }

    /** Why [g] would be refused (strategy.rs `guards_problem`); null when fine. */
    fun guardsProblem(g: EntryGuards?): String? {
        val x = g ?: return null
        fun bad(v: Double, lo: Double, hi: Double) = !v.isFinite() || (v != 0.0 && (v < lo || v > hi))
        if (bad(x.spreadGuardK, 1.0, 20.0)) return "Skip a wide spread: 1 to 20 times the usual, or 0 for off"
        if (x.openGuardMinutes !in 0..1440) return "Wait after the open: 0 to 1440 minutes"
        if (bad(x.gapGuardAtr, 0.1, 20.0)) return "Skip after a gap: 0.1 to 20 × ATR, or 0 for off"
        if (bad(x.volTargetPct, 0.1, 100.0)) return "Size to volatility: 0.1% to 100% a year, or 0 for off"
        if (bad(x.volMaxLeverage, 0.1, 100.0)) return "Most leverage for volatility sizing: 0.1 to 100 times, or 0 for off"
        if (bad(x.tickVolGuardK, 1.0, 20.0)) return "Skip a tick burst: 1 to 20 times the usual volatility, or 0 for off"
        return null
    }

    /** What the builder holds between steps, and what the React Native app sends to save one. */
    @Serializable
    data class Draft(
        /** Null for a new strategy; the id when editing one. */
        val id: String? = null,
        val name: String = "",
        val market: String = "",
        val timeframe: String = "H1",
        val template: String = "breakout",
        /** Knob values by key; a switch is 1 or 0. */
        val values: Map<String, Double> = emptyMap(),
        val stop: StopMode = StopMode("atr", padAtr = null, multiple = 1.5),
        val tpR: Double = 2.0,
        val riskPct: Double = 0.5,
        /**
         * True when this draft carries the parts below (the native builder and
         * [fromStrategy] set it). A draft without it, from an older React
         * Native screen, leaves those parts of the saved strategy as they are.
         */
        val plan: Boolean = false,
        /** More entry triggers besides the main one, at most [StrategyPlan.MAX_TRIGGERS]. */
        val triggers: List<Trigger> = emptyList(),
        /** "all" (every trigger within [withinBars] candles) or "any". */
        val combine: String = "all",
        val withinBars: Int = 0,
        val confirmations: List<Confirmation> = emptyList(),
        /** Its own exits in R; null leaves it to the account's break-even and trailing. */
        val exits: StrategyExits? = null,
        /** When it may trade; null keeps the saved hours (a new one gets weekdays, or every day for crypto). */
        val session: Session? = null,
        /** Where the target goes; null is [tpR] times the stop. */
        val target: TargetMode? = null,
        /** More markets the same strategy runs on, besides [market]; each keeps its own trade limit. */
        val alsoMarkets: List<String> = emptyList(),
        /** Whose Trade management runs its trades: null or "own" is [exits], "account" the account's. */
        val management: String? = null,
        /**
         * Candles it waits after a trade before the next, when not the usual 3:
         * a ready-made strategy opened in the builder keeps its own (Connors
         * RSI(2) waits none). Null is the usual 3.
         */
        val cooldownBars: Int? = null,
        /** Checks before each entry (spread, rollover, opening, gap, volatility sizing); null keeps the saved ones. */
        val guards: EntryGuards? = null,
    ) {
        /** Every market it runs on, [market] first. */
        val markets: List<String> get() = (listOf(market) + alsoMarkets).filter { it.isNotBlank() }.distinct()
        fun value(k: Knob): Double = values[k.key] ?: k.default
        fun on(key: String): Boolean = (values[key] ?: template(template)?.knobs?.firstOrNull { it.key == key }?.default ?: 0.0) >= 0.5
    }

    /** One more entry trigger: a template and its knob values. */
    @Serializable
    data class Trigger(val template: String, val values: Map<String, Double> = emptyMap()) {
        fun value(k: Knob): Double = values[k.key] ?: k.default
    }

    /** A new trigger from [templateId], filled in. */
    fun trigger(templateId: String): Trigger {
        val t = template(templateId) ?: TEMPLATES.first()
        return Trigger(t.id, t.knobs.filter { it.key != "with_bias_only" }.associate { it.key to it.default })
    }

    /** A template with everything filled in, ready to save as it is. */
    fun draft(templateId: String, market: String, timeframe: String, marketLabel: String = market): Draft {
        val t = template(templateId) ?: TEMPLATES.first()
        return Draft(
            // Template first, so a strategy of your own never reads like a Talyon one ("Gold H1 breakout").
            name = "${t.title} · $marketLabel $timeframe",
            market = market, timeframe = timeframe, template = t.id,
            values = t.knobs.associate { it.key to it.default },
            stop = t.stop, tpR = t.tpR, riskPct = 0.5, plan = true,
        )
    }

    /** [d] moved onto another template, keeping market, timeframe, risk and name. */
    fun withTemplate(d: Draft, templateId: String): Draft {
        val t = template(templateId) ?: return d
        return d.copy(template = t.id, values = t.knobs.associate { it.key to it.default }, stop = t.stop, tpR = t.tpR)
    }

    /** Why [d] cannot be saved, in plain words; null when it can. The limits are the engine's (`Model::validate`). */
    fun problem(d: Draft): String? {
        val t = template(d.template) ?: return "Choose an entry"
        if (d.name.isBlank()) return "Give it a name"
        if (d.name.length > 60) return "Keep the name to 60 characters"
        if (d.market.isBlank()) return "Choose a market"
        if (d.markets.size > 8) return "At most 8 markets for one strategy"
        if (d.timeframe !in TIMEFRAMES) return "Strategies run on ${TIMEFRAMES.joinToString(", ")}"
        for (k in t.knobs) {
            val v = d.value(k)
            if (!v.isFinite() || (!k.switch && (v < k.min || v > k.max))) return "${k.label}: ${plain(k.min)} to ${plain(k.max)}"
        }
        setupProblem(t.id, valueOf(t, d.values), d.timeframe)?.let { return it }
        dailyIndexProblem(t.id, d.timeframe, d.markets)?.let { return it }
        if (t.id == "ma_cross") crossProblem { k -> d.value(t.knobs.first { it.key == k }) }?.let { return it }
        if (t.id == "session") {
            val start = d.value(t.knobs[0]).toInt() * 60
            if (d.value(t.knobs[1]).toInt() > 1440 - start) return "The range must end by midnight UTC"
        }
        if (t.id in SETUP && d.on("higher_timeframe_trend") && 4 * slowOf(d) > 300) return "The bigger-trend filter needs a slow average of 75 candles or fewer"
        if (t.id == "failed_break" && periodsOf { d.on(it) }.isEmpty()) return "Choose yesterday, last week or last month"
        if (t.id == "level_cluster") {
            val n = clusterLines { d.on(it) }.size
            if (n < 2) return "Choose at least two lines"
            if (d.values["min_lines"]?.toInt() ?: 2 > n) return "A cluster cannot need more lines than are chosen ($n)"
        }
        levelExitBlocked(d)?.let { if (d.exits?.targetAtLevel == true) return "Turn off \"Stop the target short of a level\": the target already goes to a level" }
        when (d.stop.mode) {
            "atr" -> { val m = d.stop.multiple ?: 0.0; if (!(m > 0 && m <= 10)) return "Stop: more than 0 and at most 10 × ATR" }
            "pips" -> { val p = d.stop.pips ?: 0.0; if (!(p > 0 && p <= 100_000)) return "Stop: more than 0 pips" }
            "last_swing" -> { val p = d.stop.padAtr ?: 0.0; if (!(p >= 0 && p <= 5)) return "Padding: 0 to 5 × ATR" }
            "swing", "level", "structure_break" -> structuralProblem(d.stop)?.let { return it }
            else -> return "Choose where the stop goes"
        }
        targetProblem(d.target)?.let { return it }
        if (!(d.tpR >= 0 && d.tpR <= 20)) return "Target: up to 20 times the risk"
        if (d.tpR <= 0.0 && d.target == null && !(entryAims(entryOf(t, d.values)) && !(d.plan && d.combine == "any" && d.triggers.isNotEmpty()))) return "Target: every strategy needs one; set how many times the risk"
        if (!(d.riskPct > 0 && d.riskPct <= 100)) return "Risk per trade is more than 0% and at most 100% of equity"
        guardsProblem(d.guards)?.let { return it }
        return planProblem(d)
    }

    /** The engine's target for a strategy saved without one: no trade goes out targetless. */
    const val FALLBACK_TARGET_R = 6.0

    /** True when [s]'s entry names its own target price, so it needs no target set. */
    fun ownAim(s: Strategy): Boolean = s.target == null && !(s.combine == "any" && !s.also.isNullOrEmpty()) && entryAims(s.entry)

    private fun entryAims(e: Entry): Boolean = when (e.kind) {
        "failed_break", "level_cluster", "double_pattern" -> true
        "vwap" -> e.mode == "fade"
        else -> false
    }

    /** Why the triggers, confirmations, exits or hours of [d] would be refused; null when they would not. */
    fun planProblem(d: Draft): String? {
        if (!d.plan) return null
        if (d.triggers.size > StrategyPlan.MAX_TRIGGERS) return "At most ${StrategyPlan.MAX_TRIGGERS} more triggers"
        for (tr in d.triggers) {
            val t = template(tr.template) ?: return "Choose each trigger"
            for (k in t.knobs) {
                if (k.key == "with_bias_only") continue
                val v = tr.value(k)
                if (!v.isFinite() || (!k.switch && (v < k.min || v > k.max))) return "${t.title}: ${k.label} ${plain(k.min)} to ${plain(k.max)}"
            }
            setupProblem(t.id, valueOf(t, tr.values), d.timeframe)?.let { return "${t.title}: ${it.replaceFirstChar { c -> c.lowercase() }}" }
            dailyIndexProblem(t.id, d.timeframe, d.markets)?.let { return "${t.title}: ${it.replaceFirstChar { c -> c.lowercase() }}" }
            if (t.id == "ma_cross") crossProblem { k -> tr.value(t.knobs.first { it.key == k }) }?.let { return "${t.title}: ${it.replaceFirstChar { c -> c.lowercase() }}" }
            if (t.id == "session" && tr.value(t.knobs[1]).toInt() > 1440 - tr.value(t.knobs[0]).toInt() * 60) return "${t.title}: the range must end by midnight UTC"
        }
        if (d.combine != "all" && d.combine != "any") return "Choose All of these or Any of these"
        if (d.withinBars !in 0..StrategyPlan.MAX_WITHIN_BARS) return "All of these: within 1 to ${StrategyPlan.MAX_WITHIN_BARS} candles"
        if (d.confirmations.size > StrategyPlan.MAX_CONFIRMATIONS) return "At most ${StrategyPlan.MAX_CONFIRMATIONS} confirmations"
        for (c in d.confirmations) StrategyPlan.problem(c, d.timeframe)?.let { return it }
        StrategyPlan.flowProblem(d.markets, d.timeframe, d.confirmations)?.let { return it }
        StrategyPlan.problem(d.exits)?.let { return it }
        StrategyPlan.managementProblem(d.management)?.let { return it }
        d.session?.let {
            if (it.startMinute !in 0..1440 || it.endMinute !in 0..1440) return "Hours run from 00:00 to 24:00"
            if (it.days.size != 7) return "Choose the days it may trade"
            HoursGrid.problem(it)?.let { p -> return p }
        }
        return null
    }

    /** A structural stop the engine would refuse (StopMode::validate); null when it is fine. Missing fields take the engine's defaults. */
    fun structuralProblem(s: StopMode): String? {
        val pads = listOf(s.padAtr ?: 0.1, s.padPips ?: 0.0)
        if (pads.any { !it.isFinite() || it < 0 }) return "Stop: room past it is 0 or more"
        if (pads[0] > 5) return "Stop: at most 5 × ATR past it"
        val lo = s.minStopAtr ?: 0.25; val hi = s.maxStopAtr ?: 6.0
        if (!(lo.isFinite() && hi.isFinite() && lo >= 0 && hi > lo && hi <= 50)) return "Stop: the nearest must be below the furthest, at most 50 × ATR"
        if (s.mode != "level") { val n = s.lookback ?: 48; if (n !in 1..1000) return "Stop: look back 1 to 1,000 candles" }
        if (s.mode == "level" && s.kinds?.isEmpty() == true) return "Stop: choose at least one kind of level"
        return null
    }

    /** A target the engine would refuse (TargetMode::validate); null when it is fine. */
    fun targetProblem(t: TargetMode?): String? {
        val x = t ?: return null
        return when (x.mode) {
            "r_multiple" -> { val r = x.r ?: 2.0; if (!(r.isFinite() && r > 0 && r <= 20)) "Target: more than 0 and at most 20 times the risk" else null }
            "next_level" -> {
                val nums = listOf(x.minR ?: 1.0, x.bufferAtr ?: 0.1, x.bufferPips ?: 0.0, x.fallbackR ?: 0.0)
                when {
                    x.kinds?.isEmpty() == true -> "Target: choose at least one kind of level"
                    nums.any { !it.isFinite() || it < 0 } -> "Target: every number is 0 or more"
                    (x.minR ?: 1.0) > 20 || (x.fallbackR ?: 0.0) > 20 -> "Target: at most 20 times the risk"
                    (x.bufferAtr ?: 0.1) > 5 -> "Target: at most 5 × ATR short of the level"
                    else -> null
                }
            }
            else -> "Choose where the target goes"
        }
    }

    private fun slowOf(d: Draft): Int = if (d.template == "pullback") (d.values["slow"] ?: 48.0).toInt() else 48

    /** True for a market that trades at weekends, so its strategy runs every day. */
    fun tradesWeekends(symbol: String): Boolean {
        val s = symbol.uppercase()
        return listOf("BTC", "ETH", "LTC", "XRP", "SOL", "ADA", "DOGE", "BNB", "DOT", "BCH", "LINK", "AVAX", "CRYPTO", "BITCOIN").any { s.startsWith(it) }
    }

    /**
     * The engine's strategy for [d]. Editing ([base] is the saved one) keeps
     * what the builder does not ask about: the switch, hours, limits and
     * exits. A new one starts switched off.
     */
    fun toStrategy(d: Draft, base: Strategy? = null): Strategy {
        problem(d)?.let { throw IllegalArgumentException(it) }
        val t = template(d.template)!!
        // An entry the builder did not change is kept exactly as saved, with any model settings it does not show.
        val mainSaved = base?.let { b -> templateOf(b.entry, b.withBiasOnly)?.let { it.first to entryValues(template(it.first)!!, it.second) } }
        val entry = if (base != null && mainSaved == (t.id to entryValues(t, d.values))) base.entry else entryOf(t, d.values)
        val bias = SETUP[t.id] == null && d.on("with_bias_only")
        // A stop the builder did not change stays as it was saved.
        val stop = if (base != null && d.stop == base.stop) base.stop else when (d.stop.mode) {
            "atr" -> StopMode("atr", padAtr = null, multiple = d.stop.multiple)
            "pips" -> StopMode("pips", padAtr = null, pips = d.stop.pips)
            // A stop at structure keeps every field of its own; problem() refused any mode not listed here.
            "swing", "structure_break" -> StopMode(d.stop.mode, padAtr = d.stop.padAtr, padPips = d.stop.padPips, lookback = d.stop.lookback,
                minStopAtr = d.stop.minStopAtr, maxStopAtr = d.stop.maxStopAtr)
            "level" -> StopMode("level", padAtr = d.stop.padAtr, padPips = d.stop.padPips, kinds = d.stop.kinds,
                minStopAtr = d.stop.minStopAtr, maxStopAtr = d.stop.maxStopAtr)
            else -> StopMode("last_swing", padAtr = d.stop.padAtr ?: 0.25)
        }
        val start = base ?: Strategy(
            id = d.id ?: newId(), enabled = false,
            session = Session(days = if (tradesWeekends(d.market)) List(7) { true } else listOf(true, true, true, true, true, false, false)),
            cooldownBars = d.cooldownBars ?: 3,
        )
        val made = start.copy(
            name = d.name.trim(), symbols = d.markets, timeframe = d.timeframe,
            entry = entry, withBiasOnly = bias, riskPct = d.riskPct, stop = stop, tpR = d.tpR,
        )
        if (!d.plan) return made.copy(target = base?.target)
        val also = d.triggers.mapIndexed { i, tr ->
            val tt = template(tr.template)!!
            val saved = base?.also?.getOrNull(i)
            val savedAs = saved?.let { o -> templateOf(decodeEntry(o), true)?.let { it.first to entryValues(template(it.first)!!, it.second) } }
            if (saved != null && savedAs == (tt.id to entryValues(tt, tr.values))) saved else entryJson(entryOf(tt, tr.values))
        }
        val g = d.guards ?: EntryGuards.of(made)
        return made.copy(
            spreadGuardK = g.spreadGuardK, rolloverGuard = g.rolloverGuard, openGuardMinutes = g.openGuardMinutes,
            gapGuardAtr = g.gapGuardAtr, volTargetPct = g.volTargetPct, volMaxLeverage = g.volMaxLeverage,
            tickVolGuardK = g.tickVolGuardK,
            also = also.ifEmpty { null },
            // How triggers combine means nothing without a second one, so it is left out then.
            combine = if (also.isNotEmpty() && d.combine == "any") "any" else null,
            withinBars = d.withinBars.takeIf { also.isNotEmpty() && it > 0 },
            confirmations = d.confirmations.ifEmpty { null },
            exits = d.exits,
            session = d.session ?: made.session,
            target = d.target,
            // Its own is the engine's default, which it leaves out.
            management = Strategy.MANAGEMENT_ACCOUNT.takeIf { d.management == it },
        )
    }

    /** The values of [t]'s knobs that reach its entry (the bias switch is the strategy's, not the entry's). */
    private fun entryValues(t: Template, values: Map<String, Double>): Map<String, Double> =
        t.knobs.filter { it.key != "with_bias_only" }.associate { it.key to (values[it.key] ?: it.default) }

    /** The engine's entry for template [t] with these knob values. */
    private fun entryOf(t: Template, values: Map<String, Double>): Entry {
        fun v(i: Int) = values[t.knobs[i].key] ?: t.knobs[i].default
        fun knob(key: String): Double = valueOf(t, values)(key)
        fun on(key: String) = (values[key] ?: t.knobs.firstOrNull { it.key == key }?.default ?: 0.0) >= 0.5
        val setup = SETUP[t.id]
        return if (setup != null) Entry(kind = "research", model = buildJsonObject {
            put("setup", setup)
            when (t.id) {
                "pullback" -> { put("fast", v(0).toInt()); put("slow", v(1).toInt()) }
                "gap" -> put("min_gap_atr", v(0))
                "session" -> { put("session_start_utc", v(0).toInt() * 60); put("session_range_minutes", v(1).toInt()) }
                // The engine leaves its defaults out of the JSON (setups.rs), and so does the builder, so a ready-made one comes back as it was.
                "rsi_pullback" -> {
                    put("slow", knob("slow").toInt())
                    knob("rsi_period").toInt().let { if (it != 2) put("rsi_period", it) }
                    knob("rsi_level").let { if (it != 10.0) put("rsi_level", it) }
                }
                "bollinger_squeeze" -> {
                    put("lookback", knob("lookback").toInt())
                    knob("band_sd").let { if (it != 2.0) put("band_sd", it) }
                    knob("squeeze_bars").toInt().let { if (it != 120) put("squeeze_bars", it) }
                }
                "inside_bar" -> { put("fast", knob("fast").toInt()); put("slow", knob("slow").toInt()) }
                "three_closes" -> put("slow", knob("slow").toInt())
                "turn_of_month", "ibs_reversion" -> { put("slow", knob("slow").toInt()); put("long_only", true) }
                "opening_range" -> {
                    put("session_start_utc", openMinute(::knob).toInt())
                    put("session_range_minutes", knob("session_range_minutes").toInt())
                    val zone = ZONES.getOrElse(knob("clock").toInt()) { "fixed" }
                    if (zone != "fixed") put("session_zone", zone)
                }
                else -> put("lookback", v(0).toInt())
            }
            if (t.knobs.any { it.key == "long_only" } && on("long_only")) put("long_only", true)
            if (t.knobs.any { it.key == "higher_timeframe_trend" }) {
                put("higher_timeframe_trend", on("higher_timeframe_trend"))
                put("higher_timeframe_factor", 4)
            }
        }) else when (t.id) {
            "structure" -> Entry(kind = "structure_break", kinds = if (on("choch")) listOf("bos", "choch") else listOf("bos"))
            "failed_break" -> Entry(kind = "failed_break", periods = periodsOf { on(it) }, aim = if (on("aim_opposite")) "opposite" else "mid")
            "level_cluster" -> Entry(kind = "level_cluster", lines = clusterLines { on(it) }, widthAtr = values["width_atr"] ?: 0.5,
                minLines = (values["min_lines"] ?: 2.0).toInt(), aim = if (on("aim_cluster")) "next_cluster" else "next_line")
            "level" -> Entry(kind = "level_bounce", minTouches = v(0).toInt())
            "vwap_pullback", "vwap_fade" -> Entry(kind = "vwap", anchor = if (on("vwap_week")) "week" else "day",
                band = values["band"] ?: t.knobs.first { it.key == "band" }.default, mode = if (t.id == "vwap_fade") "fade" else "pullback")
            "order_block" -> Entry(kind = "order_block", pivot = (values["pivot"] ?: 2.0).toInt(), maxAge = (values["max_age"] ?: 120.0).toInt(), fresh = on("fresh"))
            "mw_second_top", "mw_break", "mw_retest" -> Entry(kind = "double_pattern", way = MW_WAYS.getValue(t.id), toleranceAtr = values["tolerance_atr"] ?: 0.3,
                depthAtr = values["depth_atr"] ?: 1.0, lookback = (values["lookback"] ?: 60.0).toInt(), pivot = 3)
            "ma_cross" -> Entry(kind = "ma_cross", fast = (values["ma_fast"] ?: 9.0).toInt(), fastMa = averageOf(values["fast_ma"]),
                slow = (values["ma_slow"] ?: 21.0).toInt(), slowMa = averageOf(values["slow_ma"]), buy = on("take_buys"), sell = on("take_sells"))
            "smt" -> Entry(
                kind = "smt",
                peer = SMT_PEERS.getOrElse((values["smt_peer"] ?: 0.0).toInt()) { "USDJPY" },
                inverted = on("smt_inverted"),
                lookback = (values["lookback"] ?: 20.0).toInt(),
                requireFullEngulfing = on("smt_full_engulfing"),
                twoSwingStop = on("smt_two_swing"),
                requireHtfIrl = on("smt_htf_irl"),
            )
            else -> Entry(kind = "trend_line_break", minScore = v(0))
        }
    }

    private val entryDecoder = kotlinx.serialization.json.Json { ignoreUnknownKeys = true; isLenient = true }

    private fun decodeEntry(o: JsonObject): Entry = runCatching { entryDecoder.decodeFromJsonElement(Entry.serializer(), o) }.getOrDefault(Entry(kind = ""))

    /** An extra trigger as the engine writes it: its kind and only that kind's fields. */
    fun entryJson(e: Entry): JsonObject = buildJsonObject {
        put("kind", e.kind)
        when (e.kind) {
            "structure_break" -> put("kinds", kotlinx.serialization.json.JsonArray(e.kinds.map { JsonPrimitive(it) }))
            "level_bounce" -> put("min_touches", e.minTouches)
            "failed_break" -> { put("periods", kotlinx.serialization.json.JsonArray(e.periods.orEmpty().map { JsonPrimitive(it) })); put("aim", e.aim ?: "opposite") }
            "level_cluster" -> {
                put("lines", kotlinx.serialization.json.JsonArray(e.lines.orEmpty().map { JsonPrimitive(it) }))
                put("width_atr", e.widthAtr ?: 0.5); put("min_lines", e.minLines ?: 2); put("aim", e.aim ?: "next_cluster")
            }
            "trend_line_break" -> put("min_score", e.minScore)
            "vwap" -> { put("anchor", e.anchor ?: "day"); put("band", e.band ?: 0.0); put("mode", e.mode ?: "pullback") }
            "order_block" -> { put("pivot", e.pivot ?: 2); put("max_age", e.maxAge ?: 120); put("fresh", e.fresh ?: true) }
            "double_pattern" -> { put("way", e.way ?: "break"); put("tolerance_atr", e.toleranceAtr ?: 0.3); put("depth_atr", e.depthAtr ?: 1.0)
                put("lookback", e.lookback ?: 60); put("pivot", e.pivot ?: 3) }
            "ma_cross" -> { put("fast", e.fast ?: 9); put("fast_ma", e.fastMa ?: "ema"); put("slow", e.slow ?: 21); put("slow_ma", e.slowMa ?: "ema")
                put("buy", e.buy ?: true); put("sell", e.sell ?: true) }
            "smt" -> {
                put("peer", e.peer ?: "USDJPY")
                put("inverted", e.inverted ?: true)
                put("lookback", e.lookback ?: 20)
                put("require_full_engulfing", e.requireFullEngulfing ?: true)
                put("two_swing_stop", e.twoSwingStop ?: true)
                put("require_htf_irl", e.requireHtfIrl ?: true)
            }
            else -> put("model", e.model)
        }
    }

    /** The template and knob values behind an engine entry; null when no template makes it. */
    private fun templateOf(e: Entry, withBias: Boolean): Pair<String, Map<String, Double>>? {
        val model = e.model
        fun num(key: String): Double? = (model[key] as? JsonPrimitive)?.doubleOrNull
        fun flag(key: String): Boolean = (model[key] as? JsonPrimitive)?.booleanOrNull == true
        return when (e.kind) {
            "research" -> {
                val setup = (model["setup"] as? JsonPrimitive)?.content ?: "trend_pullback"
                val id = SETUP.entries.firstOrNull { it.value == setup }?.key ?: return null
                val t = template(id)!!
                val v = t.knobs.associate { it.key to it.default }.toMutableMap()
                when (id) {
                    "pullback" -> { num("fast")?.let { v["fast"] = it }; num("slow")?.let { v["slow"] = it } }
                    "gap" -> num("min_gap_atr")?.let { v["min_gap_atr"] = it }
                    "session" -> { num("session_start_utc")?.let { v["session_hour"] = (it / 60).toInt().toDouble() }; num("session_range_minutes")?.let { v["session_range_minutes"] = it } }
                    "rsi_pullback" -> {
                        num("slow")?.let { v["slow"] = it }; num("rsi_period")?.let { v["rsi_period"] = it }; num("rsi_level")?.let { v["rsi_level"] = it }
                        // A fast average the builder does not show would be lost on save: such a one keeps its own settings.
                        if ("fast" in model) return null
                    }
                    "bollinger_squeeze" -> { num("lookback")?.let { v["lookback"] = it }; num("band_sd")?.let { v["band_sd"] = it }; num("squeeze_bars")?.let { v["squeeze_bars"] = it } }
                    "inside_bar" -> { num("fast")?.let { v["fast"] = it }; num("slow")?.let { v["slow"] = it } }
                    "three_closes" -> num("slow")?.let { v["slow"] = it }
                    "turn_of_month", "ibs_reversion" -> {
                        num("slow")?.let { v["slow"] = it }
                        // These buy only; one saved otherwise keeps its own settings.
                        if (!flag("long_only")) return null
                        if (model.keys.any { it !in setOf("setup", "slow", "long_only") }) return null
                    }
                    "opening_range" -> {
                        val start = (num("session_start_utc") ?: 420.0).toInt()
                        // Only starts the builder can show: on a quarter hour.
                        if (start % 15 != 0) return null
                        v["open_hour"] = (start / 60).toDouble(); v["open_minute"] = (start % 60).toDouble()
                        num("session_range_minutes")?.let { v["session_range_minutes"] = it }
                        val zone = (model["session_zone"] as? JsonPrimitive)?.content ?: "fixed"
                        v["clock"] = ZONES.indexOf(zone).takeIf { it >= 0 }?.toDouble() ?: return null
                    }
                    else -> num("lookback")?.let { v["lookback"] = it }
                }
                // Buy-only on a template without that switch would be lost on save: it keeps its own settings.
                if ("long_only" !in v && flag("long_only") && id !in DAILY_INDEX) return null
                if ("long_only" in v) v["long_only"] = if (flag("long_only")) 1.0 else 0.0
                // A bigger-trend filter on a template without that switch would be lost on save: it keeps its own settings.
                if ("higher_timeframe_trend" !in v && flag("higher_timeframe_trend")) return null
                if ("higher_timeframe_trend" in v) v["higher_timeframe_trend"] = if (flag("higher_timeframe_trend")) 1.0 else 0.0
                id to v
            }
            "structure_break" -> "structure" to mapOf("choch" to if ("choch" in e.kinds) 1.0 else 0.0, "with_bias_only" to if (withBias) 1.0 else 0.0)
            "level_bounce" -> "level" to mapOf("min_touches" to e.minTouches.toDouble(), "with_bias_only" to if (withBias) 1.0 else 0.0)
            "trend_line_break" -> "trendline" to mapOf("min_score" to e.minScore, "with_bias_only" to if (withBias) 1.0 else 0.0)
            "failed_break" -> {
                val p = e.periods ?: listOf("week")
                "failed_break" to mapOf("use_day" to if ("day" in p) 1.0 else 0.0, "use_week" to if ("week" in p) 1.0 else 0.0,
                    "use_month" to if ("month" in p) 1.0 else 0.0, "aim_opposite" to if (e.aim == "mid") 0.0 else 1.0)
            }
            "level_cluster" -> {
                val l = (e.lines ?: listOf("PDH", "PDL", "PDM", "PWH", "PWL", "PMH", "PML", "PMM")).map { it.uppercase() }
                fun has(vararg names: String) = if (names.all { it in l }) 1.0 else 0.0
                "level_cluster" to mapOf("lc_day" to has("PDH", "PDL"), "lc_day_mid" to has("PDM"), "lc_week" to has("PWH", "PWL"),
                    "lc_week_mid" to has("PWM"), "lc_month" to has("PMH", "PML"), "lc_month_mid" to has("PMM"),
                    "width_atr" to (e.widthAtr ?: 0.5), "min_lines" to (e.minLines ?: 2).toDouble(),
                    "aim_cluster" to if (e.aim == "next_line") 0.0 else 1.0)
            }
            "vwap" -> (if (e.mode == "fade") "vwap_fade" else "vwap_pullback") to mapOf(
                "vwap_week" to if (e.anchor == "week") 1.0 else 0.0, "band" to (e.band ?: if (e.mode == "fade") 2.0 else 0.0))
            "order_block" -> "order_block" to mapOf("max_age" to (e.maxAge ?: 120).toDouble(), "pivot" to (e.pivot ?: 2).toDouble(),
                "fresh" to if (e.fresh == false) 0.0 else 1.0)
            "double_pattern" -> (MW_WAYS.entries.firstOrNull { it.value == (e.way ?: "break") }?.key ?: "mw_break") to mapOf(
                "tolerance_atr" to (e.toleranceAtr ?: 0.3), "depth_atr" to (e.depthAtr ?: 1.0), "lookback" to (e.lookback ?: 60).toDouble())
            "ma_cross" -> "ma_cross" to mapOf("ma_fast" to (e.fast ?: 9).toDouble(), "fast_ma" to averageValue(e.fastMa),
                "ma_slow" to (e.slow ?: 21).toDouble(), "slow_ma" to averageValue(e.slowMa),
                "take_buys" to if (e.buy == false) 0.0 else 1.0, "take_sells" to if (e.sell == false) 0.0 else 1.0,
                "with_bias_only" to if (withBias) 1.0 else 0.0)
            "smt" -> {
                val peerIdx = SMT_PEERS.indexOfFirst { it.equals(e.peer ?: "USDJPY", ignoreCase = true) }.coerceAtLeast(0)
                "smt" to mapOf(
                    "smt_peer" to peerIdx.toDouble(),
                    "smt_inverted" to if (e.inverted == true) 1.0 else 0.0,
                    "lookback" to (e.lookback ?: 20).toDouble(),
                    "smt_full_engulfing" to if (e.requireFullEngulfing == false) 0.0 else 1.0,
                    "smt_two_swing" to if (e.twoSwingStop == false) 0.0 else 1.0,
                    "smt_htf_irl" to if (e.requireHtfIrl == false) 0.0 else 1.0,
                )
            }
            else -> null
        }
    }

    /**
     * The builder's draft for a saved strategy, to edit or duplicate it; null
     * when its entry is not one of the templates (the desk's H1 breakout, the
     * adaptive model), which keep their own settings.
     */
    fun fromStrategy(s: Strategy): Draft? {
        val (id, values) = templateOf(s.entry, s.withBiasOnly) ?: return null
        val triggers = s.also.orEmpty().map { o ->
            val (tid, v) = templateOf(decodeEntry(o), true) ?: return null
            Trigger(tid, v.filterKeys { it != "with_bias_only" })
        }
        return Draft(
            id = s.id, name = s.name, market = s.symbols.firstOrNull().orEmpty(), alsoMarkets = s.symbols.drop(1), timeframe = s.timeframe,
            template = id, values = values, stop = s.stop, tpR = s.tpR, riskPct = s.riskPct,
            plan = true, triggers = triggers, combine = s.combine ?: "all", withinBars = s.withinBars ?: 0,
            confirmations = s.confirmations.orEmpty(), exits = s.exits, session = s.session, target = s.target,
            management = s.management, cooldownBars = s.cooldownBars.takeIf { it != 3 },
            guards = EntryGuards.of(s),
        )
    }

    /** Short on purpose: MT5 keeps 31 characters of a comment, and what the id leaves is where the strategy's name goes. */
    fun newId(): String = "s" + UUID.randomUUID().toString().replace("-", "").take(6)

    /** A switched-off copy of [s] under a new id: "Copy of …". */
    fun duplicate(s: Strategy, id: String = newId()): Strategy =
        s.copy(id = id, name = ("Copy of " + s.name).take(60), enabled = false, splitFrom = "")

    /** [settings] with [s] added, or replacing the one with its id. Turning one on watches its market too. */
    fun upsert(settings: CoreSettings, s: Strategy): CoreSettings {
        val strategies = if (settings.strategies.any { it.id == s.id }) settings.strategies.map { if (it.id == s.id) s else it }
            else settings.strategies + s
        val symbols = if (s.enabled) (settings.symbols + s.symbols).distinct() else settings.symbols
        return settings.copy(strategies = strategies, symbols = symbols)
    }

    /** [settings] without strategy [id]; a built-in one too, which stops it (the list hides it, "Add back" offers it again). */
    fun remove(settings: CoreSettings, id: String): CoreSettings =
        settings.copy(strategies = settings.strategies.filterNot { it.id == id })

    /**
     * One strategy's switch, from the engine's live settings: a preset through
     * [LocalStrategies.set] (added if missing), one of your own in place. On
     * also watches its market, since the engine only streams its own symbols.
     */
    fun switched(fresh: CoreSettings, id: String, on: Boolean, brokerSymbols: Collection<String>): CoreSettings {
        val preset = LocalStrategies.Preset.values().firstOrNull { it.id == id }
        if (preset != null) return LocalStrategies.set(fresh, preset, LocalStrategies.brokerSymbol(preset, brokerSymbols), on)
        val s = fresh.strategies.firstOrNull { it.id == id } ?: throw IllegalArgumentException("This strategy is no longer on the desk")
        return upsert(fresh, s.copy(enabled = on))
    }

    /** [fresh] with strategy [id] set to [mode]; a preset is added if missing and its market watched. */
    fun withMode(fresh: CoreSettings, id: String, mode: RunMode, brokerSymbols: Collection<String>): CoreSettings {
        val switched = switched(fresh, id, mode != RunMode.OFF, brokerSymbols)
        return switched.copy(strategies = switched.strategies.map { if (it.id == id) it.withMode(mode) else it })
    }

    private fun plain(v: Double): String = if (v == Math.floor(v)) v.toLong().toString() else v.toString()
}
