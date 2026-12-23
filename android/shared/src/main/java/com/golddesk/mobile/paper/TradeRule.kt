package com.golddesk.mobile.paper

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.math.abs

/** What a rule measures, under the engine's own names (talyon-core rulebook.rs, which this follows line for line). */
internal enum class Measure(val key: String) {
    RISK_PCT("risk_pct"), OPEN_RISK_PCT("open_risk_pct"), LOTS("lots"), OPEN_TRADES("open_trades"), OPEN_TRADES_SYMBOL("open_trades_symbol"),
    TRADES_DAY("trades_day"), TRADES_DAY_SYMBOL("trades_day_symbol"), LOSSES_DAY("losses_day"), LOSS_STREAK("loss_streak"), WIN_STREAK("win_streak"),
    DAY_PNL_PCT("day_pnl_pct"), WEEK_PNL_PCT("week_pnl_pct"), DRAWDOWN_PCT("drawdown_pct"), MINUTES_SINCE_LOSS("minutes_since_loss"),
    MINUTES_SINCE_LOSS_SYMBOL("minutes_since_loss_symbol"), REWARD_RISK("reward_risk"), HAS_STOP("has_stop"), SPREAD_PIPS("spread_pips"),
    MINUTES_TO_NEWS("minutes_to_news"), MINUTES_TO_ALL_NEWS("minutes_to_all_news"), SESSION_OPEN_WAIT("session_open_wait"), WITH_TREND("with_trend"),
    ADD_TO_LOSER("add_to_loser"), OUTSIDE_HOURS("outside_hours"), STOP_FURTHER("stop_further"), STOP_REMOVED("stop_removed"),
    HOLDING_OVERNIGHT("holding_overnight"), HOLDING_WEEKEND("holding_weekend");

    /** The three whose days and hours are the measurement itself. */
    val ownClock: Boolean get() = this == OUTSIDE_HOURS || this == HOLDING_OVERNIGHT || this == HOLDING_WEEKEND
}

internal enum class RuleMoment(val key: String) { ENTRY("entry"), STOP_CHANGE("stop_change"), HOLDING("holding") }

internal sealed interface RuleAction {
    data object Refuse : RuleAction
    data object StopForDay : RuleAction
    data class Pause(val minutes: Int) : RuleAction
    data object CloseTrades : RuleAction

    /** What happens next, as the end of a refusal. */
    fun outcome(): String = when (this) {
        Refuse -> ""
        StopForDay -> " Trading stops until tomorrow."
        is Pause -> " No new trades for $minutes min."
        CloseTrades -> " The trades are closed."
    }
    fun lead(): String = when (this) {
        Refuse -> "No new trades"
        StopForDay -> "Stop all trading for the day"
        is Pause -> "Pause trading for $minutes min"
        CloseTrades -> "Close all trades"
    }
}

internal data class RuleHours(val from: Int, val to: Int, val offsetMin: Int = 0, val zone: String = "fixed") {
    fun holds(minute: Int): Boolean = if (from <= to) minute in from until to else minute >= from || minute < to
}

/** A later link of a rule: [value] more losses, or the day down to [value] %. No [measure]: together with the link above. */
internal data class RuleStep(val measure: Measure?, val value: Double, val sameDay: Boolean, val action: RuleAction)

/** A rule that could not be read whole: said as a refusal, never passed over. */
internal class RuleUnread(message: String) : IllegalStateException(message)

/** One of the trader's own rules, read whole. */
internal data class TradeRule(
    val id: String,
    val moment: RuleMoment,
    /** "own", "auto" or "all". */
    val who: String,
    val symbols: List<String>,
    val days: List<Int>,
    val hours: RuleHours?,
    val measure: Measure,
    val op: String,
    val value: Double,
    val action: RuleAction,
    val then: List<RuleStep>,
) {
    companion object {
        const val UNREAD = "One of your own rules is of a kind this app can't check on a paper account, so nothing was sent."
        private fun no(): Nothing = throw RuleUnread(UNREAD)
        private fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.contentOrNull
        private fun JsonObject.num(key: String): Double? = (this[key] as? JsonPrimitive)?.doubleOrNull?.takeIf { it.isFinite() }

        private fun action(el: Any?): RuleAction = when (el) {
            is JsonPrimitive -> when (el.contentOrNull) { "refuse" -> RuleAction.Refuse; "stop_for_day" -> RuleAction.StopForDay; "close_trades" -> RuleAction.CloseTrades; else -> no() }
            is JsonObject -> el.num("pause_minutes")?.let { RuleAction.Pause(it.toInt()) } ?: no()
            else -> no()
        }

        private fun measure(name: String?): Measure = Measure.entries.firstOrNull { it.key == name } ?: no()

        fun read(o: JsonObject): TradeRule {
            val w = o["when"] as? JsonObject ?: no(); val l = o["limit"] as? JsonObject ?: no()
            val hours = when (val h = w["hours"]) {
                null, JsonNull -> null
                is JsonObject -> RuleHours(h.num("from_min")?.toInt() ?: no(), h.num("to_min")?.toInt() ?: no(), h.num("utc_offset_min")?.toInt() ?: 0,
                    (h.text("zone") ?: "fixed").also { if (it !in setOf("fixed", "london", "new_york")) no() })
                else -> no()
            }
            fun list(key: String): JsonArray = when (val v = w[key]) { null, JsonNull -> JsonArray(emptyList()); is JsonArray -> v; else -> no() }
            return TradeRule(
                id = o.text("id").orEmpty(),
                moment = RuleMoment.entries.firstOrNull { it.key == w.text("event") } ?: no(),
                who = (w.text("who") ?: "all").also { if (it !in setOf("own", "auto", "all")) no() },
                symbols = list("symbols").map { (it as? JsonPrimitive)?.contentOrNull ?: no() },
                days = list("days").map { (it as? JsonPrimitive)?.doubleOrNull?.toInt() ?: no() },
                hours = hours, measure = measure(l.text("metric")),
                op = l.text("op")?.takeIf { it in setOf("max", "min", "is") } ?: no(),
                value = l.num("value") ?: no(), action = action(o["action"]),
                then = when (val t = o["then"]) {
                    null, JsonNull -> emptyList()
                    is JsonArray -> t.map { el ->
                        val s = el as? JsonObject ?: no()
                        when (val a = s["after"]) {
                            null, JsonNull -> RuleStep(null, 0.0, s.text("same_day") == "true", action(s["action"]))
                            is JsonObject -> RuleStep(measure(a.text("metric")).also { if (it != Measure.LOSSES_DAY && it != Measure.DAY_PNL_PCT) no() }, a.num("value") ?: no(), s.text("same_day") == "true", action(s["action"]))
                            else -> no()
                        }
                    }
                    else -> no()
                },
            )
        }
    }
}

/** Everything a rule can read about one moment. A null is "nothing to measure" (no stop, no loss yet), which breaks nothing. */
internal data class RuleFacts(
    val nowMs: Long,
    val own: Boolean = true,
    val symbol: String = "",
    val buy: Boolean = true,
    val lots: Double = 0.0,
    val hasStop: Boolean = false,
    val riskPct: Double? = null,
    val openRiskPct: Double = 0.0,
    val rewardRisk: Double? = null,
    val spreadPips: Double? = null,
    val openTrades: Int = 0,
    val openTradesSymbol: Int = 0,
    val addingToLoser: Boolean = false,
    val dayPnlPct: Double = 0.0,
    val weekPnlPct: Double = 0.0,
    val drawdownPct: Double = 0.0,
    val tradesDay: Int = 0,
    val tradesDaySymbol: Int = 0,
    val lossesDay: Int = 0,
    val lossStreak: Int = 0,
    val winStreak: Int = 0,
    val minutesSinceLoss: Double? = null,
    val minutesSinceLossSymbol: Double? = null,
    val minutesToNews: Double? = null,
    val minutesToAllNews: Double? = null,
    /** By chart hours, 1, 4 or 24: true is up. */
    val trends: Map<Int, Boolean?> = emptyMap(),
    val stopFurther: Boolean = false,
    val stopRemoved: Boolean = false,
    /** What could not be read, and why in words. A rule about one of these refuses: it is never passed over in silence. */
    val unknown: Map<Measure, String> = emptyMap(),
)

internal data class RuleRefusal(val rule: TradeRule, val message: String)

/** Where a rule with steps stands today: when each link happened, and the day's losses at that moment. */
@kotlinx.serialization.Serializable
internal data class StepsDone(val day: Long = 0, val firedMs: List<Long> = emptyList(), val lossesAt: Int = 0)

/** The engine's rule checks (rulebook.rs) for an account the engine does not hold. Pure: no clock, no reads. */
internal object RuleCheck {
    private const val EPS = 1e-9
    const val DAY_MS = 86_400_000L

    fun num(v: Double): String = if (v % 1.0 == 0.0) v.toLong().toString() else "%.2f".format(java.util.Locale.ROOT, v).trimEnd('0').trimEnd('.')
    private fun fix(v: Double, places: Int) = "%.${places}f".format(java.util.Locale.ROOT, v)
    private fun plural(v: Double, one: String, many: String) = "${num(v)} ${if (v == 1.0) one else many}"

    private fun canon(s: String): String {
        val u = s.trim().uppercase()
        for ((from, to) in listOf("GOLD" to "XAUUSD", "XBTUSD" to "BTCUSD")) if (u.startsWith(from)) return to + u.removePrefix(from)
        return u
    }
    fun covers(symbols: List<String>, symbol: String): Boolean = symbols.isEmpty() || symbols.any { canon(symbol).startsWith(canon(it)) }

    /** Weekday (1 Monday to 7 Sunday) and minute of the day on the clock the hours are read on. */
    private fun local(nowMs: Long, h: RuleHours?): Pair<Int, Int> {
        val at = Instant.ofEpochMilli(nowMs)
        val t = when (h?.zone) {
            "london" -> at.atZone(ZoneId.of("Europe/London"))
            "new_york" -> at.atZone(ZoneId.of("America/New_York"))
            else -> at.plusSeconds((h?.offsetMin ?: 0) * 60L).atZone(ZoneOffset.UTC)
        }
        return t.dayOfWeek.value to t.hour * 60 + t.minute
    }

    fun applies(r: TradeRule, moment: RuleMoment, f: RuleFacts): Boolean {
        if (r.moment != moment || r.who == "own" && !f.own || r.who == "auto" && f.own || !covers(r.symbols, f.symbol)) return false
        if (r.measure.ownClock) return true
        val (day, minute) = local(f.nowMs, r.hours)
        return (r.days.isEmpty() || day in r.days) && (r.hours == null || r.hours.holds(minute))
    }

    private fun flag(b: Boolean) = if (b) 1.0 else 0.0

    private fun sinceOpen(r: TradeRule, now: Long): Double {
        fun since(minute: Int, open: Int) = (minute + 1440 - open) % 1440
        r.hours?.let { return since(local(now, it).second, it.from).toDouble() }
        val london = local(now, RuleHours(0, 1, 0, "london")).second; val ny = local(now, RuleHours(0, 1, -300, "new_york")).second
        // Asia at midnight and London at 8, both UK; New York at 8 and US shares at 9:30, both New York.
        return minOf(since(london, 0), since(london, 480), since(ny, 480), since(ny, 570)).toDouble()
    }

    fun measured(r: TradeRule, f: RuleFacts): Double? = when (r.measure) {
        Measure.RISK_PCT -> f.riskPct
        Measure.OPEN_RISK_PCT -> f.openRiskPct
        Measure.LOTS -> f.lots
        Measure.OPEN_TRADES -> f.openTrades + 1.0
        Measure.OPEN_TRADES_SYMBOL -> f.openTradesSymbol + 1.0
        Measure.TRADES_DAY -> f.tradesDay + 1.0
        Measure.TRADES_DAY_SYMBOL -> f.tradesDaySymbol + 1.0
        Measure.LOSSES_DAY -> f.lossesDay.toDouble()
        Measure.LOSS_STREAK -> f.lossStreak.toDouble()
        Measure.WIN_STREAK -> f.winStreak.toDouble()
        Measure.DAY_PNL_PCT -> f.dayPnlPct
        Measure.WEEK_PNL_PCT -> f.weekPnlPct
        Measure.DRAWDOWN_PCT -> f.drawdownPct
        Measure.MINUTES_SINCE_LOSS -> f.minutesSinceLoss
        Measure.MINUTES_SINCE_LOSS_SYMBOL -> f.minutesSinceLossSymbol
        Measure.REWARD_RISK -> f.rewardRisk
        Measure.HAS_STOP -> flag(f.hasStop)
        Measure.SPREAD_PIPS -> f.spreadPips
        Measure.MINUTES_TO_NEWS -> f.minutesToNews
        Measure.MINUTES_TO_ALL_NEWS -> f.minutesToAllNews
        Measure.SESSION_OPEN_WAIT -> sinceOpen(r, f.nowMs)
        Measure.WITH_TREND -> f.trends[r.value.toInt()]?.let { flag(it != f.buy) }
        Measure.ADD_TO_LOSER -> flag(f.addingToLoser)
        Measure.OUTSIDE_HOURS -> local(f.nowMs, r.hours).let { (day, minute) -> flag(r.days.isNotEmpty() && day !in r.days || r.hours != null && !r.hours.holds(minute)) }
        Measure.STOP_FURTHER -> flag(f.stopFurther)
        Measure.STOP_REMOVED -> flag(f.stopRemoved)
        Measure.HOLDING_OVERNIGHT -> r.hours?.let { flag(!it.holds(local(f.nowMs, it).second)) }
        Measure.HOLDING_WEEKEND -> local(f.nowMs, r.hours).let { (day, minute) -> flag(day >= 6 || day == 5 && r.hours != null && minute >= r.hours.to) }
    }

    fun broken(r: TradeRule, f: RuleFacts): Boolean {
        if (r.measure in f.unknown) return true
        val m = measured(r, f) ?: return r.measure == Measure.WITH_TREND
        return when (r.measure) {
            Measure.WITH_TREND -> m >= 0.5
            Measure.LOSSES_DAY, Measure.LOSS_STREAK, Measure.WIN_STREAK, Measure.DRAWDOWN_PCT -> m + EPS >= r.value
            Measure.DAY_PNL_PCT, Measure.WEEK_PNL_PCT -> m <= r.value + EPS
            else -> when (r.op) { "max" -> m > r.value + EPS; "min" -> m + EPS < r.value; else -> abs(m - r.value) < EPS }
        }
    }

    private fun chart(v: Double) = if (v == 24.0) "D1" else "H${num(v)}"

    fun refusal(r: TradeRule, f: RuleFacts): String {
        f.unknown[r.measure]?.let { return "non-negotiable: \"${describe(r)}\" can't be checked on this paper account, because $it Nothing was sent." }
        val m = measured(r, f) ?: 0.0; val v = num(r.value)
        return "non-negotiable: " + when (r.measure) {
            Measure.RISK_PCT -> "this trade risks ${fix(m, 2)}% of the account; your limit is $v%."
            Measure.OPEN_RISK_PCT -> "all open trades together would risk ${fix(m, 2)}% of the account; your limit is $v%."
            Measure.LOTS -> "this trade is ${num(m)} lots; your limit is $v."
            Measure.OPEN_TRADES -> "this would make ${num(m)} trades open; your limit is $v."
            Measure.OPEN_TRADES_SYMBOL -> "this would make ${num(m)} trades open on ${f.symbol}; your limit is $v."
            Measure.TRADES_DAY -> "this would be trade ${num(m)} today; your limit is $v."
            Measure.TRADES_DAY_SYMBOL -> "this would be trade ${num(m)} today on ${f.symbol}; your limit is $v."
            Measure.LOSSES_DAY -> "${plural(m, "loss", "losses")} today; your limit is $v."
            Measure.LOSS_STREAK -> "${plural(m, "loss", "losses")} in a row today."
            Measure.WIN_STREAK -> "${plural(m, "win", "wins")} in a row today."
            Measure.DAY_PNL_PCT -> if (r.value < 0) "the day is down ${fix(-m, 1)}%; your limit is ${num(-r.value)}%." else "the day is at ${fix(m, 1)}%, below your $v% line."
            Measure.WEEK_PNL_PCT -> if (r.value < 0) "the week is down ${fix(-m, 1)}%; your limit is ${num(-r.value)}%." else "the week is at ${fix(m, 1)}%, below your $v% line."
            Measure.DRAWDOWN_PCT -> "the account is ${fix(m, 1)}% below its peak; your limit is $v%."
            Measure.MINUTES_SINCE_LOSS -> "your last loss was ${fix(m, 0)} min ago; you wait $v min."
            Measure.MINUTES_SINCE_LOSS_SYMBOL -> "your last loss on ${f.symbol} was ${fix(m, 0)} min ago; you wait $v min."
            Measure.REWARD_RISK -> "the target is ${fix(m, 2)} times the risk; you ask for at least $v."
            Measure.HAS_STOP -> if (r.value == 0.0) "this trade has no stop; every trade carries one. Set one and place it again." else "this trade carries a stop; none is allowed."
            Measure.SPREAD_PIPS -> "the spread is ${fix(m, 1)} pips; your limit is $v."
            Measure.MINUTES_TO_NEWS -> "big news is ${fix(m, 0)} min away; you wait $v min either side."
            Measure.MINUTES_TO_ALL_NEWS -> "scheduled news is ${fix(m, 0)} min away; you wait $v min either side."
            Measure.SESSION_OPEN_WAIT -> "a session opened ${fix(m, 0)} min ago; you wait $v min after the open."
            Measure.WITH_TREND -> when (val up = f.trends[r.value.toInt()]) {
                null -> "the ${chart(r.value)} trend cannot be read for this market yet, so trades of your own wait."
                else -> "this ${if (f.buy) "buy" else "sell"} is against the ${chart(r.value)} trend, which is ${if (up) "up" else "down"}."
            }
            Measure.ADD_TO_LOSER -> "this adds to a losing trade on the same market."
            Measure.OUTSIDE_HOURS -> "this is outside your trading hours (${describe(r).removeSuffix(" only")})."
            Measure.STOP_FURTHER -> "a stop is never moved further away."
            Measure.STOP_REMOVED -> "a stop is never taken off."
            Measure.HOLDING_OVERNIGHT -> r.hours?.let { "a trade is open past ${clock(it.to)}." } ?: "a trade is open overnight."
            Measure.HOLDING_WEEKEND -> "a trade is open into the weekend."
        } + r.action.outcome()
    }

    /** The first rule about this moment that is broken. */
    fun first(rules: List<TradeRule>, moment: RuleMoment, f: RuleFacts): RuleRefusal? =
        rules.firstOrNull { applies(it, moment, f) && broken(it, f) }?.let { RuleRefusal(it, refusal(it, f)) }

    /** Every link of [r] that is due now, in order: (link from 1, what it does), and where the rule then stands. */
    fun advance(r: TradeRule, done: StepsDone, f: RuleFacts): Pair<StepsDone, List<Pair<Int, RuleAction>>> {
        if (r.then.isEmpty()) return done to emptyList()
        val day = Math.floorDiv(f.nowMs, DAY_MS)
        var p = if (done.day == day) done else StepsDone(day)
        val fired = mutableListOf<Pair<Int, RuleAction>>()
        while (p.firedMs.size <= r.then.size) {
            val k = p.firedMs.size
            val due = if (k == 0) r.measure !in f.unknown && applies(r, RuleMoment.ENTRY, f) && broken(r, f) else {
                val s = r.then[k - 1]
                when (s.measure) {
                    null -> true
                    in f.unknown -> false
                    Measure.DAY_PNL_PCT -> f.dayPnlPct <= s.value + EPS
                    else -> (f.lossesDay - p.lossesAt).coerceAtLeast(0) + EPS >= s.value
                }
            }
            if (!due) break
            p = p.copy(firedMs = p.firedMs + f.nowMs, lossesAt = f.lossesDay)
            fired += (k + 1) to (if (k == 0) r.action else r.then[k - 1].action)
        }
        return p to fired
    }

    private fun trigger(s: RuleStep): String? = when (s.measure) {
        null -> null
        Measure.DAY_PNL_PCT -> "once the day is down ${num(-s.value)}%"
        else -> "${num(s.value)} more ${if (s.value == 1.0) "loss" else "losses"}${if (s.sameDay) " today" else ""}"
    }
    private fun lower(s: String) = s.replaceFirstChar { it.lowercase() }
    fun stepMessage(r: TradeRule, link: Int): String = r.then[link - 2].let { s ->
        "non-negotiable: ${trigger(s)?.replaceFirstChar { it.uppercase() } ?: "Straight after"}, step $link of ${r.then.size + 1} of your rule.${s.action.outcome()}"
    }

    fun clock(m: Int) = "%02d:%02d".format(java.util.Locale.ROOT, m / 60, m % 60)
    private fun market(s: String) = when (s.uppercase()) { "XAUUSD", "GOLD" -> "gold"; "BTCUSD" -> "bitcoin"; "NAS100" -> "Nasdaq"; "GER40" -> "DAX"; "SP500" -> "S&P 500"; else -> s }
    private fun and(items: List<String>) = if (items.size < 2) items.joinToString() else items.dropLast(1).joinToString(", ") + " and " + items.last()
    private fun days(days: List<Int>): String {
        val names = listOf("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")
        val d = days.filter { it in 1..7 }.distinct().sorted()
        return when {
            d.isEmpty() || d.size == 7 -> ""
            d.size >= 3 && d.zipWithNext().all { (a, b) -> b == a + 1 } -> "${names[d.first() - 1]} to ${names[d.last() - 1]}"
            else -> and(d.map { names[it - 1] })
        }
    }

    /** The rule as one sentence, from what it says and nothing else. */
    fun describe(r: TradeRule): String = r.then.fold(describeFirst(r)) { out, s -> out + ". Then" + (trigger(s)?.let { ", $it" } ?: "") + ": " + lower(s.action.lead()) }

    private fun describeFirst(r: TradeRule): String {
        val v = r.value; val n = num(v); val h = r.hours; val lead = r.action.lead()
        val body = when (r.measure) {
            Measure.RISK_PCT -> "No trade risks more than $n% of the account"
            Measure.OPEN_RISK_PCT -> "All open trades together risk no more than $n% of the account"
            Measure.LOTS -> "No trade is larger than $n lots"
            Measure.OPEN_TRADES -> "At most ${plural(v, "trade", "trades")} open at once"
            Measure.OPEN_TRADES_SYMBOL -> "At most ${plural(v, "trade", "trades")} open on one market"
            Measure.TRADES_DAY -> "At most ${plural(v, "trade", "trades")} a day"
            Measure.TRADES_DAY_SYMBOL -> "At most ${plural(v, "trade", "trades")} a day on one market"
            Measure.LOSSES_DAY -> "$lead after ${plural(v, "loss", "losses")} in a day"
            Measure.LOSS_STREAK -> "$lead after ${plural(v, "loss", "losses")} in a row"
            Measure.WIN_STREAK -> "$lead after ${plural(v, "win", "wins")} in a row"
            Measure.DAY_PNL_PCT -> if (v < 0) "$lead once the day is down ${num(-v)}%" else "$lead once the day is below $n%"
            Measure.WEEK_PNL_PCT -> if (v < 0) "$lead once the week is down ${num(-v)}%" else "$lead once the week is below $n%"
            Measure.DRAWDOWN_PCT -> "$lead once the account is $n% below its peak"
            Measure.MINUTES_SINCE_LOSS -> "Wait $n min after a losing trade before the next one"
            Measure.MINUTES_SINCE_LOSS_SYMBOL -> "Wait $n min after a losing trade on a market before trading it again"
            Measure.REWARD_RISK -> "Every trade aims for at least $n times what it risks"
            Measure.HAS_STOP -> if (v == 0.0) "Every trade carries a stop" else "No trade carries a stop"
            Measure.SPREAD_PIPS -> "No entries while the spread is over $n pips"
            Measure.MINUTES_TO_NEWS -> "No entries within $n min of big news"
            Measure.MINUTES_TO_ALL_NEWS -> "No entries within $n min of any scheduled news"
            Measure.SESSION_OPEN_WAIT -> "Wait $n min after a session opens before entering"
            Measure.WITH_TREND -> "Trades go with the ${chart(v)} trend"
            Measure.ADD_TO_LOSER -> "Never add to a losing trade"
            Measure.OUTSIDE_HOURS -> listOfNotNull(days(r.days).ifEmpty { null }, h?.let { "${clock(it.from)} to ${clock(it.to)}" }).joinToString(", ").let { if (it.isEmpty()) "Trading is allowed at any time" else "$it only" }
            Measure.STOP_FURTHER -> "A stop is never moved further away"
            Measure.STOP_REMOVED -> "A stop is never taken off"
            Measure.HOLDING_OVERNIGHT -> h?.let { "No trade is held past ${clock(it.to)}" } ?: "No trade is held overnight"
            Measure.HOLDING_WEEKEND -> h?.let { "Trades are closed by ${clock(it.to)} on Friday" } ?: "Trades are closed before the weekend"
        }
        val scope = buildList {
            if (r.symbols.isNotEmpty()) add("On " + and(r.symbols.map(::market)))
            if (!r.measure.ownClock) { days(r.days).ifEmpty { null }?.let(::add); h?.let { add("${clock(it.from)} to ${clock(it.to)}") } }
        }
        return if (scope.isEmpty()) body else scope.joinToString(", ") + ": " + (if (r.measure == Measure.OUTSIDE_HOURS) body else lower(body))
    }

    /** Where an unbroken rule stands, in a few words for the order card. */
    fun standing(r: TradeRule, f: RuleFacts): String {
        val v = num(r.value)
        val m = measured(r, f) ?: return if (r.measure == Measure.RISK_PCT) "measured once the trade has a stop" else "checked when you place it"
        val left = num((r.value - (m - 1)).coerceAtLeast(0.0))
        return when (r.measure) {
            Measure.TRADES_DAY -> "$left of $v left today"
            Measure.TRADES_DAY_SYMBOL -> "$left of $v left today on this market"
            Measure.OPEN_TRADES -> "$left of $v open slots free"
            Measure.OPEN_TRADES_SYMBOL -> "$left of $v open slots free on this market"
            Measure.RISK_PCT -> "${fix(m, 1)}% of $v%"
            Measure.OPEN_RISK_PCT -> "${fix(m, 1)}% of $v% open risk"
            Measure.LOTS -> "${num(m)} of $v lots"
            Measure.LOSSES_DAY -> "${num(m)} of $v losses today"
            Measure.LOSS_STREAK, Measure.WIN_STREAK -> "${num(m)} of $v in a row"
            Measure.DAY_PNL_PCT -> "day at ${fix(m, 1)}%, line at $v%"
            Measure.WEEK_PNL_PCT -> "week at ${fix(m, 1)}%, line at $v%"
            Measure.DRAWDOWN_PCT -> "${fix(m, 1)}% below peak, limit $v%"
            Measure.MINUTES_SINCE_LOSS, Measure.MINUTES_SINCE_LOSS_SYMBOL -> "${fix(m, 0)} min since your last loss, wait $v"
            Measure.REWARD_RISK -> "target ${fix(m, 2)} times the risk, you ask $v"
            Measure.SPREAD_PIPS -> "spread ${fix(m, 1)} of $v pips"
            Measure.MINUTES_TO_NEWS -> "big news ${fix(m, 0)} min away, you wait $v"
            Measure.MINUTES_TO_ALL_NEWS -> "scheduled news ${fix(m, 0)} min away, you wait $v"
            Measure.SESSION_OPEN_WAIT -> "${fix(m, 0)} min since session open, you wait $v"
            else -> "within your rule"
        }
    }
}
