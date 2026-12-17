package com.golddesk.mobile.data

/**
 * The parts of a strategy beyond its entry, stop and target: more triggers,
 * confirmations and its own exits in R. Words, defaults and the engine's own
 * limits (gd-core rules/strategy.rs `validate_plan`, rules/confirm.rs,
 * rules/exits.rs, rules/layering.rs), so the builder never saves a strategy
 * the engine refuses.
 */
object StrategyPlan {
    /** Most extra triggers, the widest window and most confirmations (MAX_ALSO, MAX_WITHIN_BARS). */
    const val MAX_TRIGGERS = 4
    const val MAX_WITHIN_BARS = 50
    const val MAX_CONFIRMATIONS = 10
    /** The window an "All of these" starts on when a second trigger is added. */
    const val DEFAULT_WITHIN_BARS = 3

    private val SECONDS = mapOf("M1" to 60L, "M5" to 300L, "M15" to 900L, "M30" to 1800L, "H1" to 3600L, "H4" to 14400L, "D1" to 86400L)

    // ---- order flow ------------------------------------------------------------

    /**
     * "Order flow agrees" reads the live exchange order flow, and only Bitcoin
     * has it. Off Bitcoin the engine refuses it, so the builder never offers it.
     * VWAP, volume and order blocks read the broker's candles and run anywhere.
     */
    fun liveFlowMarket(symbol: String): Boolean = symbol.trim().uppercase().startsWith("BTC")

    fun flowAllowed(markets: List<String>): Boolean = markets.isNotEmpty() && markets.all(::liveFlowMarket)

    /** Shown in place of "Order flow agrees" when a market other than Bitcoin is chosen. */
    const val FLOW_BITCOIN_ONLY = "Order flow agrees is for Bitcoin only: other markets have no live exchange order flow."

    /** The most candles one order-flow check may add up on [tf]: a day of live flow, at most 50. */
    fun maxFlowBars(tf: String): Int = (86_400L / (SECONDS[tf] ?: 3600L)).toInt().coerceIn(1, 50)

    /** Why the order-flow checks in [confirmations] cannot run on [markets] and [tf]; null when they can. */
    fun flowProblem(markets: List<String>, tf: String, confirmations: List<Confirmation>): String? {
        val flows = confirmations.filter { it.kind == "flow" }
        if (flows.isEmpty()) return null
        if (!flowAllowed(markets)) return "Order flow agrees needs live exchange order flow. Only Bitcoin has it: pick Bitcoin as the only market, or remove this check."
        if (flows.any { (it.bars ?: 3) > maxFlowBars(tf) }) return "Order flow agrees: at most ${maxFlowBars(tf)} candles on $tf (a day of live order flow)"
        return null
    }

    /** One kind of confirmation the builder offers, with a filled-in example. */
    data class Kind(val kind: String, val title: String, val line: String)

    val KINDS: List<Kind> = listOf(
        Kind("ema_trend", "Trend agrees", "Buys only while the fast average is above the slow one, sells only below."),
        Kind("rsi", "Momentum agrees", "RSI of the signal candle sits in a band; a sell checks the mirror band."),
        Kind("atr_band", "Market moving enough", "The average range, in pips, is inside the band you set."),
        Kind("htf_bias", "Bigger picture agrees", "The chart's bias on a longer timeframe points the trade's way."),
        Kind("near_level", "Near a zone", "The signal candle is close to a level or Fair Value Gap you choose."),
        Kind("away_from_level", "Room to run", "No day, week or month level close ahead of the entry."),
        Kind("away_from_opposing_fvg", "Clear of opposing FVG", "No unmitigated opposing Fair Value Gap close ahead of the entry."),
        Kind("candle", "Candle pattern", "The signal candle makes this pattern the trade's way."),
        Kind("vwap_side", "Right side of VWAP", "Buys only above today's VWAP, sells only below it."),
        Kind("flow", "Order flow agrees", "Live exchange buying and selling over the last few candles leans the trade's way. Bitcoin only."),
        Kind("volume", "Volume spike", "The signal candle trades well above the average volume."),
        Kind("in_order_block", "In an order block", "The signal candle sits in an unbroken order block on the trade's side."),
        Kind("rsi_divergence", "RSI divergence", "Price makes a level or new high while RSI makes a lower one (a sell); the mirror on lows for a buy."),
        Kind("when_near", "Confirm when near zone", "Trades freely in open space, but waits for a confirmation when near an FVG or day, week or month high/low/mid."),
        Kind("any_of", "Any of these (OR group)", "Passes when at least K of the chosen confirmations agree (e.g. Strong close OR Engulfing OR Pin bar)."),
    )
    val ANCHORS = listOf("day" to "Daily VWAP", "week" to "Weekly VWAP")

    val LEVEL_KINDS = listOf(
        "period_levels" to "Day, week or month H/L/M",
        "fvg" to "Fair value gap (FVG)",
        "sr_levels" to "Support or resistance",
        "session" to "Session high or low",
    )
    val PATTERNS = listOf(
        "engulfing" to "Engulfing",
        "full_engulfing" to "Full engulfing",
        "pin_bar" to "Pin bar",
        "inside_bar_break" to "Inside bar break",
        "strong_close" to "Strong close",
    )

    /** A longer timeframe [strategyTf] divides into, for the trend and bias checks; empty when there is none. */
    fun higherOf(strategyTf: String): String {
        val s = SECONDS[strategyTf] ?: return ""
        return listOf("H1", "H4", "D1").firstOrNull { val t = SECONDS.getValue(it); t > s && t % s == 0L }.orEmpty()
    }

    /** A new confirmation of [kind], filled in, fitting [strategyTf]. */
    fun example(kind: String, strategyTf: String): Confirmation = when (kind) {
        "ema_trend" -> Confirmation("ema_trend", fast = 20, slow = 50, timeframe = higherOf(strategyTf))
        "rsi" -> Confirmation("rsi", period = 14, min = 50.0, max = 80.0, mirror = true)
        "atr_band" -> Confirmation("atr_band", period = 14, minPips = 10.0, maxPips = 0.0)
        "htf_bias" -> Confirmation("htf_bias", timeframe = higherOf(strategyTf).ifEmpty { strategyTf })
        "near_level" -> Confirmation("near_level", levels = "sr_levels", maxAtr = 0.5)
        "away_from_level" -> Confirmation("away_from_level", maxAtr = 1.0)
        "away_from_opposing_fvg" -> Confirmation("away_from_opposing_fvg", maxAtr = 1.5, timeframe = higherOf(strategyTf))
        "vwap_side" -> Confirmation("vwap_side", anchor = "day")
        "flow" -> Confirmation("flow", bars = 3)
        "volume" -> Confirmation("volume", lookback = 20, min = 1.5)
        "in_order_block" -> Confirmation("in_order_block", pivot = 2, maxAge = 120)
        "rsi_divergence" -> Confirmation("rsi_divergence", period = 14, lookback = 40, recent = 10)
        "when_near" -> Confirmation(
            "when_near",
            zones = listOf("period_levels", "fvg"),
            maxAtr = 0.75,
            require = Confirmation("candle", pattern = "strong_close"),
        )
        "any_of" -> Confirmation(
            "any_of",
            minPass = 1,
            checks = listOf(
                Confirmation("candle", pattern = "strong_close"),
                Confirmation("candle", pattern = "engulfing"),
            ),
        )
        else -> Confirmation("candle", pattern = "engulfing")
    }

    /** "Trend agrees (EMA 20 over 50 on H1)": the confirmation in one line. */
    fun label(c: Confirmation): String {
        val title = KINDS.firstOrNull { it.kind == c.kind }?.title ?: c.kind
        val on = { tf: String? -> if (tf.isNullOrEmpty()) "this timeframe" else tf }
        val detail = when (c.kind) {
            "ema_trend" -> "EMA ${c.fast ?: 0} over ${c.slow ?: 0} on ${on(c.timeframe)}"
            "rsi" -> "RSI ${c.period ?: 14} between ${n(c.min)} and ${n(c.max)}" + if (c.mirror != false) ", mirrored for sells" else ""
            "atr_band" -> {
                val max = c.maxPips ?: 0.0
                "ATR ${c.period ?: 14} " + if (max > 0) "between ${n(c.minPips)} and ${n(max)} pips" else "at least ${n(c.minPips)} pips"
            }
            "htf_bias" -> "${on(c.timeframe)} bias"
            "near_level" -> "${(LEVEL_KINDS.firstOrNull { it.first == c.levels }?.second ?: "a level").lowercase()} within ${n(c.maxAtr)} ATR"
            "away_from_level" -> "no day, week or month level within ${n(c.maxAtr)} ATR ahead"
            "away_from_opposing_fvg" -> "no unmitigated opposing FVG within ${n(c.maxAtr)} ATR ahead" + if (c.timeframe.isNullOrEmpty()) "" else " (incl. ${c.timeframe})"
            "candle" -> (PATTERNS.firstOrNull { it.first == c.pattern }?.second ?: c.pattern.orEmpty()).lowercase()
            "vwap_side" -> if (c.anchor == "week") "weekly" else "daily"
            "flow" -> "last ${c.bars ?: 3} candles"
            "volume" -> "${n(c.min ?: 1.5)}× the ${c.lookback ?: 20}-candle average"
            "in_order_block" -> "up to ${c.maxAge ?: 120} candles old"
            "rsi_divergence" -> "RSI ${c.period ?: 14}, last ${c.recent ?: 10} candles against the ${c.lookback ?: 40} before"
            "when_near" -> {
                val z = c.zones.orEmpty().map { zk -> LEVEL_KINDS.firstOrNull { it.first == zk }?.second ?: zk }.joinToString(" / ")
                val req = c.require?.let(::label) ?: "confirmation"
                "within ${n(c.maxAtr ?: 0.75)} ATR of $z → $req"
            }
            "any_of" -> {
                val list = c.checks.orEmpty()
                val k = c.minPass ?: 1
                "$k of ${list.size}: " + list.joinToString(" or ") { label(it) }
            }
            else -> ""
        }
        return if (detail.isEmpty()) title else "$title ($detail)"
    }

    /** Why [c] cannot run on [strategyTf], in plain words; null when it can (Confirmation::validate). */
    fun problem(c: Confirmation, strategyTf: String, depth: Int = 0): String? {
        if (depth > 2) return "Confirmations may nest at most 2 levels deep"
        val name = KINDS.firstOrNull { it.kind == c.kind }?.title ?: return "Choose what must agree"
        fun higher(tf: String?): String? {
            if (tf.isNullOrEmpty()) return null
            val t = SECONDS[tf] ?: return "$name: choose a timeframe from M1 to D1"
            val s = SECONDS[strategyTf] ?: return null
            return if (t < s || t % s != 0L) "$name: $tf must be the strategy's timeframe or a longer one it divides into" else null
        }
        return when (c.kind) {
            "ema_trend" -> { val f = c.fast ?: 0; val sl = c.slow ?: 0
                if (f < 1 || sl <= f || sl > 500) "$name: the fast average needs fewer candles than the slow one, at most 500" else higher(c.timeframe) }
            "rsi" -> { val p = c.period ?: 14; val lo = c.min ?: -1.0; val hi = c.max ?: -1.0
                if (p !in 2..200 || !lo.isFinite() || !hi.isFinite() || lo < 0 || hi > 100 || lo >= hi) "$name: RSI 2 to 200 candles, a band from 0 to 100 with its low below its high" else null }
            "atr_band" -> { val p = c.period ?: 14; val lo = c.minPips ?: 0.0; val hi = c.maxPips ?: 0.0
                if (p !in 1..200 || !lo.isFinite() || !hi.isFinite() || lo < 0 || hi < 0 || (hi > 0 && hi <= lo)) "$name: 1 to 200 candles; the most pips 0 (no limit) or above the least" else null }
            "htf_bias" -> if (c.timeframe.isNullOrEmpty()) "$name: choose a timeframe" else higher(c.timeframe)
            "near_level", "away_from_level" -> { val a = c.maxAtr ?: 0.0
                if (c.kind == "near_level" && LEVEL_KINDS.none { it.first == c.levels }) "$name: choose a kind of level"
                else if (!a.isFinite() || a <= 0 || a > 20) "$name: more than 0 and at most 20 × ATR" else null }
            "away_from_opposing_fvg" -> { val a = c.maxAtr ?: 0.0
                if (!a.isFinite() || a <= 0 || a > 20) "$name: more than 0 and at most 20 × ATR" else higher(c.timeframe) }
            "candle" -> if (PATTERNS.none { it.first == c.pattern }) "$name: choose a pattern" else null
            "vwap_side" -> if (c.anchor != null && ANCHORS.none { it.first == c.anchor }) "$name: daily or weekly" else null
            "flow" -> if ((c.bars ?: 3) !in 1..50) "$name: 1 to 50 candles" else null
            "volume" -> { val m = c.min ?: 1.5; if ((c.lookback ?: 20) !in 5..200 || !m.isFinite() || m < 1 || m > 10) "$name: average of 5 to 200 candles, 1 to 10 times it" else null }
            "in_order_block" -> if ((c.pivot ?: 2) !in 1..20 || (c.maxAge ?: 120) !in 5..2000) "$name: swings of 1 to 20 candles, blocks 5 to 2,000 candles old" else null
            "rsi_divergence" -> { val p = c.period ?: 14; val l = c.lookback ?: 40; val r = c.recent ?: 10
                if (p !in 2..100 || l !in 10..300 || r < 1 || r + 3 >= l) "$name: RSI 2 to 100 candles, look back 10 to 300, recent shorter than the look back" else null }
            "when_near" -> {
                val z = c.zones.orEmpty()
                val a = c.maxAtr ?: 0.0
                val req = c.require
                when {
                    z.isEmpty() || z.size > 4 || z.any { zk -> LEVEL_KINDS.none { it.first == zk } } -> "$name: choose 1 to 4 zone types"
                    !a.isFinite() || a <= 0 || a > 20 -> "$name: distance must be more than 0 and at most 20 × ATR"
                    req == null -> "$name: choose the confirmation required near those zones"
                    else -> problem(req, strategyTf, depth + 1)
                }
            }
            "any_of" -> {
                val list = c.checks.orEmpty()
                val k = c.minPass ?: 1
                when {
                    list.size !in 2..6 -> "$name: choose 2 to 6 confirmations"
                    k !in 1..list.size -> "$name: at least 1 and at most ${list.size}"
                    else -> list.firstNotNullOfOrNull { problem(it, strategyTf, depth + 1) }
                }
            }
            else -> null
        }
    }

    // ---- exits ---------------------------------------------------------------

    /** The exits, each off by default, with the line under its switch. */
    enum class Exit(val title: String, val line: String) {
        BREAKEVEN("Move stop to break-even", "Moves the stop to entry once the trade is this many R ahead."),
        TRAIL("Trail the stop", "Follows price at a distance in ATR once the trade is this many R ahead."),
        LEVEL("Stop the target short of a day/week/month level", "Brings the target in just before the first day, week or month level in the way."),
        ADD("Add with the trade", "Adds to a winning trade each time it runs on; the whole basket never risks more than the first trade."),
        CANDLES("Stop behind recent candles", "Keeps the stop at the lowest low of the last this many candles (highest high for a sell). It only ever moves closer."),
        AVERAGE("Close past an average", "Closes the trade once a candle closes past the average of the last this many closes, in the trade's favour."),
        AFTER("Close after a number of candles", "Closes the trade at the close of this many candles after the entry, win or lose."),
    }

    /** Fewest and most candles the two candle exits read (gd-core rules/exits.rs MAX_EXIT_BARS). */
    const val MIN_EXIT_CANDLES = 2
    const val MAX_EXIT_CANDLES = 250

    const val EXITS_NOTE = "Exits set here replace the account's break-even and trailing for this strategy. With none on, the account's run its trades, unless its stop or target is set from market structure: then the stop and target stay where they were placed."

    // ---- take partials ----------------------------------------------------------

    /** Most partial steps (gd-core rules/exits.rs MAX_PARTIALS). */
    const val MAX_PARTIALS = 4
    const val PARTIALS_TITLE = "Take partials"
    const val PARTIALS_LINE = "Closes a share of the lots the trade opened with each time it is this many R ahead. A share smaller than the broker's smallest lot is skipped."

    /** One step in words: "Close 50% at 1R". */
    fun partialLine(p: Partial): String = "Close ${n(p.closePct)}% at ${n(p.atR)}R"

    /** [exits] with one more step, a little further on than the last; at most [MAX_PARTIALS]. */
    fun withPartialAdded(exits: StrategyExits?): StrategyExits? {
        val base = exits ?: StrategyExits()
        val now = base.partials.orEmpty()
        if (now.size >= MAX_PARTIALS) return exits
        val left = 100.0 - now.sumOf { it.closePct }
        if (left <= 0) return exits
        val next = Partial(atR = (now.lastOrNull()?.atR ?: 0.0) + 1.0, closePct = minOf(50.0, left))
        return base.copy(partials = now + next)
    }

    /** [exits] without step [i]; the last one off gives null when nothing else is on. */
    fun withPartialRemoved(exits: StrategyExits?, i: Int): StrategyExits? {
        val base = exits ?: return null
        val now = base.partials.orEmpty().filterIndexed { k, _ -> k != i }
        val next = base.copy(partials = now.ifEmpty { null })
        return if (next.anyOn) next else null
    }

    /** [exits] with step [i] replaced. */
    fun withPartial(exits: StrategyExits?, i: Int, p: Partial): StrategyExits? {
        val base = exits ?: return null
        return base.copy(partials = base.partials.orEmpty().mapIndexed { k, old -> if (k == i) p else old })
    }

    /** Why the steps would be refused (StrategyExits::validate). */
    fun partialsProblem(partials: List<Partial>?): String? {
        val ps = partials.orEmpty()
        if (ps.size > MAX_PARTIALS) return "Take partials: at most $MAX_PARTIALS steps"
        var last = 0.0
        for (p in ps) {
            if (!p.atR.isFinite() || p.atR <= 0 || p.atR > 20) return "Take partials: each step more than 0 and at most 20R"
            if (p.atR <= last) return "Take partials: each step further on than the one before"
            if (!p.closePct.isFinite() || p.closePct <= 0 || p.closePct > 100) return "Take partials: close more than 0% and at most 100%"
            last = p.atR
        }
        if (ps.sumOf { it.closePct } > 100 + 1e-9) return "Take partials: the steps close at most 100% in all"
        return null
    }

    // ---- trade management: the strategy's own or the account's ---------------------

    const val MANAGEMENT_TITLE = "Trade management"
    const val MANAGEMENT_OWN = "This strategy's own"
    const val MANAGEMENT_ACCOUNT = "The account's"
    const val MANAGEMENT_ACCOUNT_LINE = "Using the account's Trade management"
    const val MANAGEMENT_ALL_LINE = "The account's Trade management runs every strategy (Trade management settings)."
    const val USE_FOR_ALL = "Use for all strategies"
    const val USE_FOR_ALL_LINE = "Use the account's Trade management for all strategies. Turn it off and each strategy goes back to its own choice."

    /** Why [management] would be refused: only its own (null or "own") or the account's. */
    fun managementProblem(management: String?): String? =
        if (management == null || management == Strategy.MANAGEMENT_OWN || management == Strategy.MANAGEMENT_ACCOUNT) null
        else "Trade management: this strategy's own or the account's"

    fun isOn(exits: StrategyExits?, e: Exit): Boolean = when (e) {
        Exit.BREAKEVEN -> (exits?.breakevenR ?: 0.0) > 0
        Exit.TRAIL -> (exits?.trailAfterR ?: 0.0) > 0
        Exit.LEVEL -> exits?.targetAtLevel == true
        Exit.ADD -> exits?.pyramid != null
        Exit.CANDLES -> (exits?.trailBars ?: 0) > 0
        Exit.AVERAGE -> (exits?.closePastAverage ?: 0) > 0
        Exit.AFTER -> (exits?.exitAfterBars ?: 0) > 0
    }

    /**
     * [exits] with one exit switched. Turning the first one on starts from the
     * engine's defaults; turning the last one off gives null: the account's
     * rules manage the strategy again, unless its stop or target is set from
     * market structure (then nothing moves the stop: see [accountRunsStops]).
     */
    fun switched(exits: StrategyExits?, e: Exit, on: Boolean): StrategyExits? {
        val base = exits ?: StrategyExits()
        val next = when (e) {
            Exit.BREAKEVEN -> base.copy(breakevenR = if (on) 1.0 else 0.0)
            Exit.TRAIL -> base.copy(trailAfterR = if (on) 1.5 else 0.0)
            Exit.LEVEL -> base.copy(targetAtLevel = on)
            Exit.ADD -> base.copy(pyramid = if (on) WithTrade() else null)
            Exit.CANDLES -> base.copy(trailBars = if (on) 20 else 0)
            Exit.AVERAGE -> base.copy(closePastAverage = if (on) 5 else 0)
            Exit.AFTER -> base.copy(exitAfterBars = if (on) 5 else 0)
        }
        return if (next.anyOn) next else null
    }

    /** Entries whose replayed stop and target are the plan (Strategy::owns_management_under). */
    private val OWNED_ENTRIES = setOf("deterministic", "h1_breakout")
    const val NO_STOP_MOVES = "None: the stop and target stay where they were placed"
    const val ACCOUNT_STOPS_OFF = "None: the account's break-even and trailing are off, so the stop and target stay where they were placed"
    const val STOP_NEVER_MOVED = "no break-even or trailing"
    const val ACCOUNT_STOPS_OFF_HINT = "The account's break-even and trailing are off (Trade management), so nothing moves this strategy's stop. Turn on break-even or trailing below, or in Trade management."

    /**
     * True when the engine runs the account's break-even and trailing on this
     * strategy's trades, as gd-core's `Strategy::owns_management_under` decides:
     * the account's picked (or used for all), or nothing of its own (no exits,
     * a stop and target that are not set from market structure, an entry
     * whose replay does not fix them).
     */
    fun accountRunsStops(st: Strategy, accountForAll: Boolean): Boolean =
        accountForAll || st.usesAccountManagement ||
            !(st.entry.kind in OWNED_ENTRIES || st.exits != null || st.stop.structural || st.target?.mode == "next_level")

    /** Break-even or trailing is on in the account's Trade management for any of [symbols] (every set when empty). */
    fun accountMovesStops(s: CoreSettings, symbols: List<String>): Boolean {
        val sets = if (symbols.isEmpty()) listOf(s.defaultRules) + s.rules.values
            else symbols.map { sym -> s.rules.entries.firstOrNull { it.key.equals(sym, ignoreCase = true) }?.value ?: s.defaultRules }
        return sets.any { it.breakeven.enabled || it.trailing.enabled }
    }

    /**
     * What moves this strategy's stop, in one line. [accountMoves] is whether
     * the account's break-even or trailing is on for its markets (null when
     * not known); [accountRuns] whether the engine hands its trades to them.
     */
    fun exitsLine(exits: StrategyExits?, accountRuns: Boolean, accountMoves: Boolean?): String = when {
        accountRuns && accountMoves == false -> ACCOUNT_STOPS_OFF
        accountRuns -> "The account's break-even and trailing"
        exits == null -> NO_STOP_MOVES
        else -> exitsLine(exits)
    }

    /** The plan in one line for the review: "Break-even at 1R · Trail after 1.5R by 1 ATR". */
    fun exitsLine(exits: StrategyExits?): String {
        if (exits == null) return "The account's break-even and trailing"
        val parts = buildList {
            if (exits.breakevenR > 0) add("Break-even at ${n(exits.breakevenR)}R")
            if (exits.trailAfterR > 0) add("Trail after ${n(exits.trailAfterR)}R by ${n(exits.trailAtr)} ATR")
            if (exits.targetAtLevel) add("Target short of a level")
            exits.pyramid?.let {
                val where = if (it.atZone) "Add at the next zone after a reaction" else "Add every ${n(it.stepR)}R"
                // Every add is profit-locked (owner, 22 Nov): unset reads as break-even.
                val lock = it.lockR ?: 0.0
                add("$where, up to ${it.maxAdds}" + if (lock > 0) ", locking ${n(lock)}R" else ", never below break-even")
            }
            exits.partials.orEmpty().forEach { add(partialLine(it)) }
            if (exits.trailBars > 0) add("Stop follows the last ${exits.trailBars} candles' low (high for a sell)")
            if (exits.closePastAverage > 0) add("Close once a candle closes past the ${exits.closePastAverage}-candle average")
            if (exits.exitAfterBars > 0) add("Close after ${exits.exitAfterBars} candles")
        }
        val moves = exits.breakevenR > 0 || exits.trailAfterR > 0 || exits.trailBars > 0 || exits.pyramid != null
        return (if (moves || parts.isEmpty()) parts else parts + STOP_NEVER_MOVED).joinToString(" · ").ifEmpty { NO_STOP_MOVES }
    }

    /** Why [exits] would be refused, in plain words (StrategyExits::validate, WithTrade::validate). */
    fun problem(exits: StrategyExits?): String? {
        val x = exits ?: return null
        val all = listOf(x.breakevenR, x.lockR, x.trailAfterR, x.trailAtr, x.levelMinR, x.levelBufferAtr)
        if (all.any { !it.isFinite() || it < 0 }) return "Exits: every number is 0 or more"
        if (x.breakevenR > 20 || x.trailAfterR > 20 || x.levelMinR > 20) return "Exits: at most 20R"
        if (x.breakevenR > 0 && x.lockR >= x.breakevenR) return "Break-even: the locked profit must be below the trigger"
        if (x.trailAfterR > 0 && !(x.trailAtr > 0 && x.trailAtr <= 20)) return "Trail: more than 0 and at most 20 × ATR"
        if (x.levelBufferAtr > 5) return "Target short of a level: a gap of at most 5 × ATR"
        if (x.trailBars == 1 || x.trailBars !in 0..250) return "Stop behind recent candles: 2 to 250 candles"
        if (x.closePastAverage == 1 || x.closePastAverage !in 0..250) return "Close past an average: 2 to 250 candles"
        if (x.exitAfterBars !in 0..250) return "Close after a number of candles: 1 to 250 candles"
        partialsProblem(x.partials)?.let { return it }
        x.pyramid?.let { p ->
            if (!p.stepR.isFinite() || p.stepR <= 0 || p.stepR > 20) return "Add with the trade: every 0 to 20R"
            if (p.maxAdds !in 1..10) return "Add with the trade: 1 to 10 adds"
            p.lockR?.let { l -> if (!l.isFinite() || l < 0 || l > 10) return "Lock profit on every add: 0 to 10R" }
            if (p.at != null && p.at != WithTrade.STEP && p.at != WithTrade.ZONE) return "Add with the trade: every N R or at the next zone"
            if (p.atZone && p.lockR == null) return "Adds at the next zone always lock the trade at break-even or better"
            if (p.lotRule.rule == "scale") { val f = p.lotRule.factor ?: 0.0; if (!f.isFinite() || f <= 0 || f > 10) return "Add with the trade: a size factor of at most 10" }
        }
        return null
    }

    private fun n(v: Double?): String {
        val x = v ?: 0.0
        return if (x == Math.floor(x) && kotlin.math.abs(x) < 1e9) x.toLong().toString() else x.toString()
    }
}

/**
 * The account's layering, named as in the React Native app and the website
 * (docs/UX_GUIDE.md): "Add with the trade" or "Add on pullbacks (against the
 * move)", evenly spaced or at support and resistance.
 */
object LayeringWords {
    const val WITH_TRADE = "Add with the trade"
    const val PULLBACKS = "Add on pullbacks (against the move)"
    const val WITH_TRADE_LINE = "Adds only while the trade is working, each time price moves this many times the first trade's risk beyond the last fill. Every stop moves so the whole trade never risks more than the first one did."
    const val LOCK = "Lock profit on every add"
    const val LOCK_LINE = "Each add moves every stop to where the whole trade still makes at least this much, so an add can never turn a winner into a loser, even at 0.01 lot. 0 = never below break-even. An add whose stop would sit too close to price is skipped."
    const val PULLBACK_LINE = "Adds as price goes against the trade, which makes a losing trade bigger."
    const val WHERE = "Where to add"
    const val AT_STEP = "Every N R"
    const val AT_ZONE = "At the next zone after a reaction"
    const val ZONE_LINE = "Adds when price pulls back into the next order block on the trade's side, beyond the last fill, and a closed candle turns back the trade's way. Never before the trade is in profit."
    const val ZONE_LOCK_LINE = "Each add moves every stop so the whole trade can't lose."

    /** [now] moved to [mode] ("with_trade", "pips" or "levels"), each with the engine's defaults. */
    fun switchedTo(now: LayerMode, mode: String): LayerMode = when (mode) {
        "with_trade" -> LayerMode("with_trade", stepR = now.stepR ?: 1.0, maxAdds = now.maxAdds ?: 2, requireProtected = now.requireProtected ?: true)
        "levels" -> LayerMode("levels", minGapPips = now.minGapPips ?: 10.0)
        else -> LayerMode("pips", spacingPips = now.spacingPips ?: 20.0)
    }
}
