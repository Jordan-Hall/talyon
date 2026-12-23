package com.golddesk.mobile.data

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/** The groups the metric picker is shown in. */
enum class RuleGroup(val title: String) {
    Risk("Risk and size"),
    Trades("Trades and timing"),
    Results("Results and losses"),
    Market("Market conditions"),
    Stops("Stops"),
    Holding("Holding"),
}

/**
 * Every measure the engine can check (serde names from the engine's `Metric`).
 * [yesNo] measures take no number: the rule either applies or not, and the
 * engine wants [flagValue] as their value. [negate] measures are entered as a
 * positive loss ("3" means down 3%) and sent as a negative limit.
 */
enum class RuleMetric(
    val key: String,
    val label: String,
    val group: RuleGroup,
    val op: String,
    val unit: String,
    private val lo: Double = 0.0,
    private val hi: Double = 1.0,
    val event: String = "entry",
    val yesNo: Boolean = false,
    val flagValue: Double = 1.0,
    val negate: Boolean = false,
) {
    RiskPct("risk_pct", "Most to risk on one trade", RuleGroup.Risk, "max", "% of the account", 0.0, 20.0),
    OpenRiskPct("open_risk_pct", "Most all open trades risk together", RuleGroup.Risk, "max", "% of the account", 0.0, 100.0),
    Lots("lots", "Largest trade size", RuleGroup.Risk, "max", "lots", 0.0, 100.0),
    RewardRisk("reward_risk", "Least reward for the risk taken", RuleGroup.Risk, "min", "times the risk", 0.0, 10.0),

    OpenTrades("open_trades", "Most trades open at once", RuleGroup.Trades, "max", "trades", 0.0, 100.0),
    OpenTradesSymbol("open_trades_symbol", "Most trades open on one market", RuleGroup.Trades, "max", "trades", 0.0, 100.0),
    TradesDay("trades_day", "Most trades in a day", RuleGroup.Trades, "max", "trades", 0.0, 100.0),
    TradesDaySymbol("trades_day_symbol", "Most trades in a day on one market", RuleGroup.Trades, "max", "trades", 0.0, 100.0),
    MinutesSinceLoss("minutes_since_loss", "Wait after a losing trade", RuleGroup.Trades, "min", "minutes", 0.0, 1440.0),
    MinutesSinceLossSymbol("minutes_since_loss_symbol", "Wait after a losing trade on that market", RuleGroup.Trades, "min", "minutes", 0.0, 1440.0),
    SessionOpenWait("session_open_wait", "Wait after a session opens (skip open noise)", RuleGroup.Trades, "min", "minutes", 1.0, 180.0),
    OutsideHours("outside_hours", "Only trade on the days and hours below", RuleGroup.Trades, "is", "", yesNo = true),
    AddToLoser("add_to_loser", "Never add to a losing trade", RuleGroup.Trades, "is", "", yesNo = true),

    LossesDay("losses_day", "After this many losses in a day", RuleGroup.Results, "max", "losses", 0.0, 100.0),
    LossStreak("loss_streak", "After this many losses in a row", RuleGroup.Results, "max", "losses", 0.0, 100.0),
    WinStreak("win_streak", "After this many wins in a row", RuleGroup.Results, "max", "wins", 0.0, 100.0),
    DayPnlPct("day_pnl_pct", "Once the day is down by", RuleGroup.Results, "min", "%", -100.0, 100.0, negate = true),
    WeekPnlPct("week_pnl_pct", "Once the week is down by", RuleGroup.Results, "min", "%", -100.0, 100.0, negate = true),
    DrawdownPct("drawdown_pct", "Once the account is this far below its peak", RuleGroup.Results, "max", "%", 0.0, 100.0),

    SpreadPips("spread_pips", "No entries when the spread is over", RuleGroup.Market, "max", "pips", 0.0, 1000.0),
    MinutesToNews("minutes_to_news", "No entries near red-folder (high-impact) news", RuleGroup.Market, "min", "minutes", 0.0, 1440.0),
    MinutesToAllNews("minutes_to_all_news", "No entries near any scheduled news (all impacts)", RuleGroup.Market, "min", "minutes", 0.0, 1440.0),
    WithTrend("with_trend", "Only trade with the trend on a chart", RuleGroup.Market, "is", "hours: 1, 4 or 24", 1.0, 24.0),

    HasStop("has_stop", "Every trade must carry a stop", RuleGroup.Stops, "is", "", yesNo = true, flagValue = 0.0),
    StopFurther("stop_further", "Never move a stop further away", RuleGroup.Stops, "is", "", event = "stop_change", yesNo = true),
    StopRemoved("stop_removed", "Never remove a stop", RuleGroup.Stops, "is", "", event = "stop_change", yesNo = true),

    HoldingOvernight("holding_overnight", "Do not hold trades overnight", RuleGroup.Holding, "is", "", event = "holding", yesNo = true),
    HoldingWeekend("holding_weekend", "Do not hold trades over the weekend", RuleGroup.Holding, "is", "", event = "holding", yesNo = true);

    val isHolding: Boolean get() = event == "holding"

    /** The range the engine takes, losses as negative numbers. */
    val least: Double get() = lo
    val most: Double get() = hi

    /** The range a person types in (losses are typed as positive numbers). */
    val typedMin: Double get() = if (negate) 0.0 else lo
    val typedMax: Double get() = hi

    companion object {
        fun byKey(key: String): RuleMetric? = values().firstOrNull { it.key == key }
        fun inGroup(g: RuleGroup): List<RuleMetric> = values().filter { it.group == g }
    }
}

enum class RuleWho(val key: String, val label: String) {
    All("all", "All trades"), Own("own", "By hand"), Auto("auto", "Automatic");

    companion object { fun byKey(key: String?): RuleWho = values().firstOrNull { it.key == key } ?: All }
}

enum class RuleAction(val key: String, val label: String) {
    Refuse("refuse", "Refuse"),
    StopForDay("stop_for_day", "Stop for the day"),
    Pause("pause_minutes", "Pause"),
    CloseTrades("close_trades", "Close trades");
}

/** What sets off a later step of a rule ("If this happens next"). */
enum class StepTrigger(val label: String) {
    MoreLosses("More losses"),
    DayDown("The day is down by"),
    StraightAfter("Straight after"),
}

/**
 * One later step of a rule (the engine's `ChainStep`): armed only once the step above it has happened, and every
 * step starts over at the next trading day. [value] is the number of more losses, or the day's loss in % typed
 * as a positive number. [sameDay] only changes the words ("1 more loss today").
 */
data class StepDraft(
    val trigger: StepTrigger = StepTrigger.MoreLosses,
    val value: String = "1",
    val action: RuleAction = RuleAction.StopForDay,
    val pauseMinutes: String = "30",
    val sameDay: Boolean = true,
) {
    /** Plain words for what is wrong, or null. [lowestDayDown] is the deepest "day is down" % above this step. */
    fun problem(above: RuleAction, lowestDayDown: Double?): String? {
        if (trigger !in triggersAfter(above)) return "That cannot come after the step above."
        if (action !in actionsFor(above, trigger)) return "That action cannot come after the step above."
        when (trigger) {
            StepTrigger.MoreLosses -> {
                val n = value.trim().toIntOrNull() ?: return "Enter how many more losses."
                if (n !in 1..10) return "More losses must be a whole number from 1 to 10."
            }
            StepTrigger.DayDown -> {
                val v = value.trim().toDoubleOrNull() ?: return "Enter how far down the day is, in %."
                if (v <= 0.0 || v > 100.0) return "The day's loss must be between 0% and 100%."
                if (lowestDayDown != null && v <= lowestDayDown) return "The day must be down more than ${RuleDraft.num(lowestDayDown)}% for this step to happen."
            }
            StepTrigger.StraightAfter -> {}
        }
        if (action == RuleAction.Pause) {
            val m = pauseMinutes.trim().toIntOrNull() ?: return "Enter how many minutes to pause."
            if (m !in 1..1440) return "A pause is 1 to 1,440 minutes."
        }
        return null
    }

    /** The step as the engine takes it. */
    fun toJson(): JsonObject = buildJsonObject {
        when (trigger) {
            StepTrigger.MoreLosses -> put("after", buildJsonObject {
                put("metric", "losses_day"); put("op", "max"); put("value", value.trim().toIntOrNull() ?: 0); put("window", "day")
            })
            StepTrigger.DayDown -> put("after", buildJsonObject {
                val v = value.trim().toDoubleOrNull() ?: 0.0
                put("metric", "day_pnl_pct"); put("op", "min"); put("value", RuleDraft.numberElement(-v)); put("window", "day")
            })
            StepTrigger.StraightAfter -> {}
        }
        put("same_day", trigger == StepTrigger.MoreLosses && sameDay)
        put("action", actionElement(action, pauseMinutes))
    }

    /** The engine's words for this step at the end of a read-back: ". Then, 1 more loss today: stop all trading for the day". */
    fun tail(): String {
        val what = when (action) {
            RuleAction.Pause -> "pause trading for ${pauseMinutes.trim()} min"
            RuleAction.StopForDay -> "stop all trading for the day"
            RuleAction.CloseTrades -> "close all trades"
            RuleAction.Refuse -> "no new trades"
        }
        return when (trigger) {
            StepTrigger.MoreLosses -> {
                val n = value.trim().toIntOrNull() ?: 0
                ". Then, $n more ${if (n == 1) "loss" else "losses"}${if (sameDay) " today" else ""}: $what"
            }
            StepTrigger.DayDown -> ". Then, once the day is down ${RuleDraft.num(value.trim().toDoubleOrNull() ?: 0.0)}%: $what"
            StepTrigger.StraightAfter -> ". Then: $what"
        }
    }

    companion object {
        /** The triggers that can follow a step that does [above]: after stopping for the day only closing is left. */
        fun triggersAfter(above: RuleAction): List<StepTrigger> = when (above) {
            RuleAction.CloseTrades -> emptyList()
            RuleAction.StopForDay -> listOf(StepTrigger.StraightAfter)
            else -> listOf(StepTrigger.MoreLosses, StepTrigger.DayDown, StepTrigger.StraightAfter)
        }

        /** The actions a step can take: straight after (or after stopping for the day) only closing all trades. */
        fun actionsFor(above: RuleAction, trigger: StepTrigger): List<RuleAction> =
            if (trigger == StepTrigger.StraightAfter || above == RuleAction.StopForDay) listOf(RuleAction.CloseTrades)
            else listOf(RuleAction.Pause, RuleAction.StopForDay, RuleAction.CloseTrades)

        /** A first choice that can follow [above]. */
        fun after(above: RuleAction): StepDraft {
            val t = triggersAfter(above).firstOrNull() ?: StepTrigger.StraightAfter
            val a = actionsFor(above, t).let { if (RuleAction.StopForDay in it) RuleAction.StopForDay else it.first() }
            return StepDraft(trigger = t, action = a)
        }

        /** A step from the engine's JSON, or null when it is not one this app can show in the form. */
        fun from(o: JsonObject): StepDraft? {
            val action = o["action"]
            val pause = (action as? JsonObject)?.get("pause_minutes")?.jsonPrimitive?.intOrNull
            val act = if (pause != null) RuleAction.Pause
                else RuleAction.values().firstOrNull { it.key == (action as? JsonPrimitive)?.contentOrNull } ?: return null
            val after = o["after"] as? JsonObject
            val sameDay = (o["same_day"] as? JsonPrimitive)?.contentOrNull == "true"
            val v = after?.get("value")?.jsonPrimitive?.doubleOrNull
            return when (after?.get("metric")?.jsonPrimitive?.contentOrNull) {
                null -> StepDraft(StepTrigger.StraightAfter, "", act, (pause ?: 30).toString(), false)
                "losses_day" -> StepDraft(StepTrigger.MoreLosses, RuleDraft.num(v ?: 1.0), act, (pause ?: 30).toString(), sameDay)
                "day_pnl_pct" -> StepDraft(StepTrigger.DayDown, RuleDraft.num(-(v ?: 0.0)), act, (pause ?: 30).toString(), false)
                else -> null
            }
        }
    }
}

internal fun actionElement(action: RuleAction, pauseMinutes: String): JsonElement =
    if (action == RuleAction.Pause) buildJsonObject { put("pause_minutes", pauseMinutes.trim().toIntOrNull() ?: 0) }
    else JsonPrimitive(action.key)

/** The clock the hours are read on. UTC is the engine's "fixed" zone. */
enum class RuleZone(val key: String, val label: String) {
    London("london", "London"), NewYork("new_york", "New York"), Utc("fixed", "UTC");

    companion object { fun byKey(key: String?): RuleZone = values().firstOrNull { it.key == key } ?: Utc }
}

/**
 * A rule being written or edited. Everything here is plain text or a choice,
 * so the form can hold half-typed input; [problem] says what is missing and
 * [toJson] builds the rule the engine takes. [base] is the rule being edited:
 * the fields the form does not show (id, note, since) are carried over.
 */
data class RuleDraft(
    val metric: RuleMetric = RuleMetric.RiskPct,
    val value: String = "",
    val markets: String = "",
    val days: Set<Int> = emptySet(),
    val from: String = "",
    val to: String = "",
    val zone: RuleZone = RuleZone.London,
    val who: RuleWho = RuleWho.All,
    val action: RuleAction = RuleAction.Refuse,
    val pauseMinutes: String = "30",
    val utcOffsetMin: Int = 0,
    val base: JsonObject? = null,
    /** The later steps, in order (a chained rule). */
    val steps: List<StepDraft> = emptyList(),
) {
    /** The actions that make sense for this measure: closing trades only for holding ones. */
    val allowedActions: List<RuleAction> get() = allowedActions(metric)

    /** This draft with another measure: keeps what still fits, resets what does not. Steps go when the measure cannot have them. */
    fun withMetric(m: RuleMetric): RuleDraft {
        val okActions = allowedActions(m)
        return copy(metric = m, value = if (m == metric) value else "",
            action = if (action in okActions) action else okActions.first(),
            steps = if (canChain(m)) steps else emptyList())
    }

    /** What the step above step [i] does (the rule itself for the first step). */
    fun aboveStep(i: Int): RuleAction = if (i == 0) action else steps[i - 1].action

    /** True when one more step can go under the last one. */
    val canAddStep: Boolean get() = canChain(metric) && steps.size + 1 < MAX_LINKS && StepDraft.triggersAfter(aboveStep(steps.size)).isNotEmpty()

    /** The deepest "day is down" % above step [i], to keep a later one deeper still. */
    fun lowestDayDown(i: Int): Double? {
        var low: Double? = if (metric == RuleMetric.DayPnlPct) value.trim().toDoubleOrNull() else null
        for (s in steps.take(i)) if (s.trigger == StepTrigger.DayDown) s.value.trim().toDoubleOrNull()?.let { low = maxOf(low ?: it, it) }
        return low
    }

    private val hasHours: Boolean get() = from.isNotBlank() || to.isNotBlank()

    /** Plain words for what is wrong, or null when the rule can be saved. */
    fun problem(): String? {
        if (!metric.yesNo) {
            val v = value.trim().toDoubleOrNull() ?: return "Enter a number for the value."
            if (v < metric.typedMin || v > metric.typedMax) return "The value must be between ${num(metric.typedMin)} and ${num(metric.typedMax)}."
            if (metric == RuleMetric.WithTrend && v != 1.0 && v != 4.0 && v != 24.0) return "The trend chart must be 1, 4 or 24 hours."
        }
        if (symbols().size > 10) return "A rule can name at most 10 markets."
        if (hasHours) {
            val f = minutes(from) ?: return "Write the start time like 09:00."
            val t = minutes(to) ?: return "Write the end time like 17:00."
            if (f == t) return "The hours must start and end at different times."
        }
        if (metric == RuleMetric.OutsideHours && days.isEmpty() && !hasHours) return "Pick the days or the hours when trading is allowed."
        if (metric == RuleMetric.HoldingOvernight && !hasHours) return "Pick the hours trades may be held, like 00:00 to 21:00."
        if (action !in allowedActions) return "That action does not fit this measure."
        if (action == RuleAction.Pause) {
            val m = pauseMinutes.trim().toIntOrNull() ?: return "Enter how many minutes to pause."
            if (m !in 1..1440) return "A pause is 1 to 1,440 minutes."
        }
        if (steps.isNotEmpty() && !canChain(metric)) return "Only a rule about losses or the day's result can have steps after it."
        if (steps.size + 1 > MAX_LINKS) return "A rule can have at most $MAX_LINKS steps."
        steps.forEachIndexed { i, s -> s.problem(aboveStep(i), lowestDayDown(i))?.let { return "Step ${i + 2}: $it" } }
        return null
    }

    private fun symbols(): List<String> = markets.split(',', ' ', ';').map { it.trim().uppercase() }.filter { it.isNotEmpty() }

    /** The rule as the engine takes it. Call only when [problem] is null. */
    fun toJson(): JsonObject {
        val typed = if (metric.yesNo) metric.flagValue else (value.trim().toDoubleOrNull() ?: 0.0)
        val limitValue = if (metric.negate) -typed else typed
        val oldWindow = base?.get("limit")?.jsonObject?.let { l ->
            if (l["metric"]?.jsonPrimitive?.contentOrNull == metric.key) l["window"]?.jsonPrimitive?.contentOrNull else null
        }
        val whenObj = buildJsonObject {
            put("event", metric.event)
            put("who", who.key)
            put("symbols", JsonArray(symbols().map { JsonPrimitive(it) }))
            put("days", JsonArray(days.sorted().map { JsonPrimitive(it) }))
            if (hasHours) put("hours", buildJsonObject {
                put("from_min", minutes(from) ?: 0)
                put("to_min", minutes(to) ?: 0)
                put("utc_offset_min", when (zone) { RuleZone.Utc -> utcOffsetMin; RuleZone.London -> 0; RuleZone.NewYork -> -300 })
                put("zone", zone.key)
            })
        }
        val limitObj = buildJsonObject {
            put("metric", metric.key)
            put("op", metric.op)
            put("value", numberElement(limitValue))
            put("window", oldWindow ?: windowFor(metric))
        }
        val actionEl: JsonElement = actionElement(action, pauseMinutes)
        return buildJsonObject {
            base?.forEach { (k, v) -> if (k != "when" && k != "limit" && k != "action" && k != "then") put(k, v) }
            put("when", whenObj)
            put("limit", limitObj)
            put("action", actionEl)
            // No steps: no "then" at all, exactly as an older app sends a rule.
            if (steps.isNotEmpty()) put("then", JsonArray(steps.map { it.toJson() }))
        }
    }

    companion object {
        /** At most this many steps in one rule, the rule itself included (the engine's `MAX_LINKS`). */
        const val MAX_LINKS = 5

        /** The measures a rule with steps can start from: losses and the day's (or week's, or peak's) result. */
        fun canChain(m: RuleMetric): Boolean = m in setOf(RuleMetric.LossesDay, RuleMetric.LossStreak, RuleMetric.DayPnlPct,
            RuleMetric.WeekPnlPct, RuleMetric.DrawdownPct)

        /** The steps of a rule's JSON ("then"), empty when it has none. */
        fun stepsOf(rule: JsonObject): List<JsonObject> = (rule["then"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }

        /** What the last link of a rule's JSON does, or null when it is unknown to this app. */
        fun lastAction(rule: JsonObject): RuleAction? {
            val a = stepsOf(rule).lastOrNull()?.get("action") ?: rule["action"]
            if ((a as? JsonObject)?.get("pause_minutes") != null) return RuleAction.Pause
            return RuleAction.values().firstOrNull { it.key == (a as? JsonPrimitive)?.contentOrNull }
        }

        /** True when a step can go under the last link of a rule read or built elsewhere. */
        fun canAddStep(rule: JsonObject): Boolean {
            val m = RuleMetric.byKey((rule["limit"] as? JsonObject)?.get("metric")?.jsonPrimitive?.contentOrNull ?: return false) ?: return false
            val last = lastAction(rule) ?: return false
            return canChain(m) && stepsOf(rule).size + 1 < MAX_LINKS && StepDraft.triggersAfter(last).isNotEmpty()
        }

        /** The deepest "day is down" % in a rule's JSON, as a positive number, or null. */
        fun lowestDayDown(rule: JsonObject): Double? {
            val limit = rule["limit"] as? JsonObject
            val values = buildList {
                if (limit?.get("metric")?.jsonPrimitive?.contentOrNull == "day_pnl_pct") limit["value"]?.jsonPrimitive?.doubleOrNull?.let { add(-it) }
                for (s in stepsOf(rule)) {
                    val a = s["after"] as? JsonObject ?: continue
                    if (a["metric"]?.jsonPrimitive?.contentOrNull == "day_pnl_pct") a["value"]?.jsonPrimitive?.doubleOrNull?.let { add(-it) }
                }
            }
            return values.maxOrNull()
        }

        /** [rule] with [step] under its last link. */
        fun withStep(rule: JsonObject, step: StepDraft): JsonObject = buildJsonObject {
            rule.forEach { (k, v) -> if (k != "then") put(k, v) }
            put("then", JsonArray(stepsOf(rule) + step.toJson()))
        }

        fun allowedActions(m: RuleMetric): List<RuleAction> =
            if (m.isHolding) listOf(RuleAction.CloseTrades)
            else listOf(RuleAction.Refuse, RuleAction.StopForDay, RuleAction.Pause)

        /** The window the engine's English reader gives each measure. */
        fun windowFor(m: RuleMetric): String = when (m) {
            RuleMetric.RiskPct, RuleMetric.Lots, RuleMetric.RewardRisk, RuleMetric.HasStop, RuleMetric.AddToLoser,
            RuleMetric.StopFurther, RuleMetric.StopRemoved -> "trade"
            RuleMetric.TradesDay, RuleMetric.TradesDaySymbol, RuleMetric.LossesDay, RuleMetric.LossStreak,
            RuleMetric.WinStreak, RuleMetric.DayPnlPct -> "day"
            RuleMetric.WeekPnlPct -> "week"
            RuleMetric.DrawdownPct -> "peak"
            else -> "now"
        }

        /** A draft from a rule's JSON, or null when the rule uses a measure this form does not know. */
        fun from(rule: JsonObject): RuleDraft? {
            val limit = rule["limit"] as? JsonObject ?: return null
            val metric = RuleMetric.byKey(limit["metric"]?.jsonPrimitive?.contentOrNull ?: return null) ?: return null
            val w = rule["when"] as? JsonObject ?: return null
            val raw = limit["value"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            val hours = w["hours"] as? JsonObject
            val action = rule["action"]
            val pause = (action as? JsonObject)?.get("pause_minutes")?.jsonPrimitive?.intOrNull
            val act = when {
                pause != null -> RuleAction.Pause
                else -> RuleAction.values().firstOrNull { it.key == (action as? JsonPrimitive)?.contentOrNull } ?: RuleAction.Refuse
            }
            // A step this form cannot show would be lost on save: such a rule is not edited here.
            val steps = stepsOf(rule).map { StepDraft.from(it) ?: return null }
            return RuleDraft(
                steps = steps,
                metric = metric,
                value = if (metric.yesNo) "" else num(if (metric.negate) -raw else raw),
                markets = (w["symbols"] as? JsonArray)?.joinToString(", ") { it.jsonPrimitive.content }.orEmpty(),
                days = (w["days"] as? JsonArray)?.mapNotNull { it.jsonPrimitive.intOrNull }?.toSet().orEmpty(),
                from = hours?.get("from_min")?.jsonPrimitive?.intOrNull?.let(::clock).orEmpty(),
                to = hours?.get("to_min")?.jsonPrimitive?.intOrNull?.let(::clock).orEmpty(),
                zone = if (hours == null) RuleZone.London else RuleZone.byKey(hours["zone"]?.jsonPrimitive?.contentOrNull),
                who = RuleWho.byKey(w["who"]?.jsonPrimitive?.contentOrNull),
                action = act,
                pauseMinutes = (pause ?: 30).toString(),
                utcOffsetMin = hours?.get("utc_offset_min")?.jsonPrimitive?.intOrNull ?: 0,
                base = rule,
            )
        }

        fun clock(m: Int): String = "%02d:%02d".format(m / 60, m % 60)

        /** "9:30" or "09:30" as minutes of the day, or null. */
        fun minutes(text: String): Int? {
            val p = text.trim().split(':')
            if (p.size != 2) return null
            val h = p[0].toIntOrNull() ?: return null
            val m = p[1].toIntOrNull() ?: return null
            return if (h in 0..23 && m in 0..59) h * 60 + m else null
        }

        internal fun num(v: Double): String =
            if (v == Math.floor(v) && Math.abs(v) < 1e9) v.toLong().toString() else v.toString()

        internal fun numberElement(v: Double): JsonElement =
            if (v == Math.floor(v) && Math.abs(v) < 1e9) JsonPrimitive(v.toLong()) else JsonPrimitive(v)

        /** 1-tap preset values for each numeric metric so non-technical users can build rules by tapping. */
        fun quickValues(m: RuleMetric): List<Pair<String, String>> = when (m) {
            RuleMetric.RiskPct -> listOf("0.5%" to "0.5", "1%" to "1", "2%" to "2")
            RuleMetric.OpenRiskPct -> listOf("2%" to "2", "3%" to "3", "5%" to "5")
            RuleMetric.Lots -> listOf("0.01" to "0.01", "0.02" to "0.02", "0.05" to "0.05", "0.10" to "0.1")
            RuleMetric.RewardRisk -> listOf("1:1" to "1", "1.5R" to "1.5", "2R" to "2", "3R" to "3")
            RuleMetric.OpenTrades, RuleMetric.OpenTradesSymbol -> listOf("1" to "1", "2" to "2", "3" to "3", "5" to "5")
            RuleMetric.TradesDay, RuleMetric.TradesDaySymbol -> listOf("3" to "3", "5" to "5", "8" to "8", "10" to "10")
            RuleMetric.MinutesSinceLoss, RuleMetric.MinutesSinceLossSymbol -> listOf("30 min" to "30", "1 hour" to "60", "3 hours" to "180")
            RuleMetric.SessionOpenWait -> listOf("15 min" to "15", "30 min" to "30", "45 min" to "45", "60 min" to "60")
            RuleMetric.LossesDay, RuleMetric.LossStreak -> listOf("2 losses" to "2", "3 losses" to "3", "4 losses" to "4")
            RuleMetric.WinStreak -> listOf("3 wins" to "3", "5 wins" to "5")
            RuleMetric.DayPnlPct -> listOf("2%" to "2", "3%" to "3", "5%" to "5")
            RuleMetric.WeekPnlPct -> listOf("5%" to "5", "8%" to "8", "10%" to "10")
            RuleMetric.DrawdownPct -> listOf("5%" to "5", "8%" to "8", "10%" to "10")
            RuleMetric.SpreadPips -> listOf("3 pips" to "3", "5 pips" to "5", "8 pips" to "8")
            RuleMetric.MinutesToNews -> listOf("15 min" to "15", "30 min" to "30", "60 min" to "60")
            RuleMetric.MinutesToAllNews -> listOf("10 min" to "10", "15 min" to "15", "30 min" to "30")
            RuleMetric.WithTrend -> listOf("H1 (1h)" to "1", "H4 (4h)" to "4", "D1 (24h)" to "24")
            else -> emptyList()
        }
    }

    /** Plain-English live preview of this rule and any chained steps, shown before saving. */
    fun previewLinks(): List<String> {
        val v = value.trim().ifBlank { "…" }
        val actWords = when (action) {
            RuleAction.Refuse -> "block new entries"
            RuleAction.StopForDay -> "stop all trading for the day"
            RuleAction.Pause -> "pause trading for ${pauseMinutes.trim().ifBlank { "30" }} min"
            RuleAction.CloseTrades -> "close open trades"
        }
        val first = when (metric) {
            RuleMetric.RiskPct -> "Never risk more than $v% on one trade"
            RuleMetric.OpenRiskPct -> "All open trades risk at most $v% combined"
            RuleMetric.Lots -> "No trade larger than $v lots"
            RuleMetric.RewardRisk -> "Every trade must target at least ${v}R"
            RuleMetric.OpenTrades -> "At most $v open trades at once"
            RuleMetric.OpenTradesSymbol -> "At most $v open trades on one market"
            RuleMetric.TradesDay -> "At most $v trades a day"
            RuleMetric.TradesDaySymbol -> "At most $v trades a day on one market"
            RuleMetric.MinutesSinceLoss -> "Wait $v min after any losing trade"
            RuleMetric.MinutesSinceLossSymbol -> "Wait $v min after a loss on the same market"
            RuleMetric.SessionOpenWait -> "Wait $v min after a session opens before entering"
            RuleMetric.OutsideHours -> {
                val hoursPart = if (from.isNotBlank() && to.isNotBlank()) "$from–$to ${zone.label}" else "selected days/hours"
                "Only trade during $hoursPart"
            }
            RuleMetric.AddToLoser -> "Never add to a losing trade"
            RuleMetric.LossesDay -> "After $v losses in a day: $actWords"
            RuleMetric.LossStreak -> "After $v losses in a row: $actWords"
            RuleMetric.WinStreak -> "After $v wins in a row: $actWords"
            RuleMetric.DayPnlPct -> "Once the day is down $v%: $actWords"
            RuleMetric.WeekPnlPct -> "Once the week is down $v%: $actWords"
            RuleMetric.DrawdownPct -> "Once account is $v% below peak: $actWords"
            RuleMetric.SpreadPips -> "No entries when spread is over $v pips"
            RuleMetric.MinutesToNews -> "No entries within $v min of red-folder (high-impact) news"
            RuleMetric.MinutesToAllNews -> "No entries within $v min of any scheduled news"
            RuleMetric.WithTrend -> "Only trade with the ${when (v) { "1" -> "H1"; "24" -> "D1"; else -> "H4" }} trend"
            RuleMetric.HasStop -> "Every trade must have a protective stop"
            RuleMetric.StopFurther -> "Never widen a stop loss"
            RuleMetric.StopRemoved -> "Never remove a stop loss"
            RuleMetric.HoldingOvernight -> "Close trades before ${to.ifBlank { "21:00" }} ${zone.label}"
            RuleMetric.HoldingWeekend -> "Close all trades before the weekend"
        }
        val scope = buildList {
            if (markets.isNotBlank()) add("on ${markets.trim().uppercase()}")
            if (who != RuleWho.All) add("(${who.label.lowercase()})")
        }.joinToString(" ")
        val headline = if (scope.isBlank()) first else "$first $scope"
        return listOf(headline) + steps.map { RulebookWords.links("x" + it.tail()).last() }
    }
}
