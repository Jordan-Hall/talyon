package com.golddesk.mobile.paper

import com.golddesk.mobile.data.CalendarView
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreDeal
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.TicketRuleLine
import com.golddesk.mobile.hub.RuleSync
import com.golddesk.mobile.ui.PaperLogic
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlin.math.abs
import kotlin.math.max

/** Small text store: SharedPreferences in the app, a map in tests. */
internal interface Keep {
    fun get(key: String): String?
    fun put(key: String, value: String?)
}

/** What the rules need from outside the paper account. */
internal interface RuleSources {
    /** The MT5 account's rules, or null when there is no MT5 account. Throws, in words, when there is one and its rules are not known. */
    suspend fun mt5Rules(): List<JsonObject>?
    /** Null when no calendar can be read now. */
    suspend fun calendar(): CalendarView?
    suspend fun bars(symbol: String, tf: String, count: Int): List<CoreBar>
}

/** The MT5 account's rules, with the last good copy kept for when its engine does not answer. */
internal class Mt5Rules(private val keep: Keep, private val account: () -> String?, private val read: suspend () -> List<JsonObject>?) {
    suspend fun rules(): List<JsonObject>? {
        val who = account() ?: return null
        val fresh = try { read() } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
        val slot = "mt5_rules:$who"
        if (fresh != null) { keep.put(slot, JsonArray(fresh).toString()); return fresh }
        val last = keep.get(slot)?.let { runCatching { RuleSync.rules(Json.parseToJsonElement(it), "kept on this phone") }.getOrNull() }
        return last ?: throw RuleUnread("Your own rules are kept with your MT5 account, and it has not answered yet, so they can't be checked. Nothing was sent.")
    }
}

/** An order as the rules see it. */
internal data class RuleOrder(val symbol: String, val buy: Boolean, val lots: Double, val entry: Double, val sl: Double, val tp: Double)

/** What a rule has set going on this account, kept between looks. */
@Serializable
internal data class RuleStanding(
    /** No new trades until then, and why. */
    val until: Long = 0,
    val why: String = "",
    val steps: Map<String, StepsDone> = emptyMap(),
    val week: Long = 0,
    val weekEquity: Double = 0.0,
    /** Trades a step asked to have closed (id to why), and how often each was tried. */
    val toClose: Map<Long, String> = emptyMap(),
    val tries: Map<Long, Int> = emptyMap(),
)

/** Today's trades counted from the account's own list, as the web counts them (desk-counts.ts). */
internal data class DayCounts(
    val trades: Int, val tradesSymbol: Int, val losses: Int, val lossStreak: Int, val winStreak: Int, val lastLossMs: Long?, val lastLossSymbolMs: Long?,
) {
    companion object {
        fun of(deals: List<CoreDeal>, open: Set<Long>, symbol: String, nowMs: Long): DayCounts {
            val today = Math.floorDiv(nowMs, RuleCheck.DAY_MS) * 86_400
            data class Closed(val symbol: String, val money: Double, val at: Long)
            val byTrade = deals.groupBy { it.positionId }
            val entries = byTrade.mapNotNull { (_, rows) -> rows.filter { it.entry == "in" }.minByOrNull { it.time }?.takeIf { it.time >= today } }
            // A trade part closed is not over yet.
            val closed = byTrade.filter { it.key !in open }.mapNotNull { (_, rows) ->
                rows.filter { it.entry != "in" }.maxOfOrNull { it.time }?.let { Closed(rows.first().symbol, rows.sumOf(CoreDeal::net), it) }
            }.sortedBy { it.at }
            var losses = 0; var down = 0; var up = 0
            for (t in closed) if (t.at >= today) {
                if (t.money < 0) { losses++; down++; up = 0 } else if (t.money > 0) { up++; down = 0 }
            }
            return DayCounts(entries.size, entries.count { it.symbol == symbol }, losses, down, up,
                closed.lastOrNull { it.money < 0 }?.at?.times(1000), closed.lastOrNull { it.money < 0 && it.symbol == symbol }?.at?.times(1000))
        }
    }
}

/**
 * The trader's own rules on a paper account: the ones kept with it and the MT5
 * account's, both. A rule that can't be read or measured refuses the order and
 * says why; none is ever passed over in silence.
 */
internal class PaperRules(private val book: PaperBook, private val sources: RuleSources, private val keep: Keep, private val clock: () -> Long = System::currentTimeMillis) {
    private val slot = "standing:${book.key}"
    private fun standing(): RuleStanding = keep.get(slot)?.let { runCatching { Json.decodeFromString(RuleStanding.serializer(), it) }.getOrNull() } ?: RuleStanding()
    private fun save(s: RuleStanding) = keep.put(slot, Json.encodeToString(RuleStanding.serializer(), s))

    /** Both books as they are written, each rule once. Throws in words when either can't be read. */
    suspend fun raw(): List<JsonObject> {
        val own = try { book.rulebook(clock()).rules } catch (e: CancellationException) { throw e } catch (e: RuleSync.Unreadable) { throw RuleUnread("${e.message} Nothing was sent.") }
        catch (_: Exception) { throw RuleUnread("This paper account's own rules did not load, so they can't be checked. Nothing was sent.") }
        val mt5 = try { sources.mt5Rules() } catch (e: RuleSync.Unreadable) { throw RuleUnread("${e.message} Nothing was sent.") }
        return (own + mt5.orEmpty()).distinctBy { RuleSync.said(it, withId = false) }
    }

    suspend fun rules(): List<TradeRule> = raw().mapIndexed { i, r -> TradeRule.read(r).let { if (it.id.isEmpty()) it.copy(id = "rule$i") else it } }

    /** How far a rule with steps has got today: when each step happened. */
    fun stepsToday(id: String): List<Long> = standing().steps[id]?.takeIf { it.day == Math.floorDiv(clock(), RuleCheck.DAY_MS) }?.firedMs.orEmpty()

    /** A new trading week starts from what the account is worth when it is first seen in it. */
    private fun withWeek(s: RuleStanding, look: PaperLook, deals: List<CoreDeal>): RuleStanding {
        val now = clock(); val day = Math.floorDiv(now, RuleCheck.DAY_MS); val week = Math.floorDiv(day + 3, 7L)
        if (s.week == week || look.account.unpriced > 0) return s
        // First seen part way through the week: take off what was made since Monday, when the list goes back that far.
        val monday = (week * 7 - 3) * 86_400
        val made = deals.filter { it.time >= monday }.sumOf(CoreDeal::net)
        return s.copy(week = week, weekEquity = if (goesBackTo(look, monday * 1000)) look.account.balance - made else 0.0)
    }

    private fun goesBackTo(look: PaperLook, ms: Long): Boolean = look.account.tradesSinceMs?.let { it <= ms } ?: look.account.recentTrades.let { t -> t.size < book.tradesKept || t.minOf { it.closedMs } < ms }

    private suspend fun facts(rules: List<TradeRule>, look: PaperLook, symbol: String, s: RuleStanding, deals: List<CoreDeal>, order: RuleOrder? = null, spec: CoreSpec? = null): RuleFacts {
        val now = clock(); val a = look.account
        val unknown = mutableMapOf<Measure, String>()
        fun lost(why: String, vararg of: Measure) = of.forEach { unknown[it] = why }
        val open = a.positions; val today = Math.floorDiv(now, RuleCheck.DAY_MS)
        val counts = DayCounts.of(deals, open.map { it.id }.toSet(), symbol, now)
        if (!goesBackTo(look, today * RuleCheck.DAY_MS)) lost(if (a.tradesSinceMs != null) "this account does not list all of today's trades." else "this account lists only its last ${book.tradesKept} trades and today has more.",
            Measure.TRADES_DAY, Measure.TRADES_DAY_SYMBOL, Measure.LOSSES_DAY, Measure.LOSS_STREAK, Measure.WIN_STREAK, Measure.MINUTES_SINCE_LOSS, Measure.MINUTES_SINCE_LOSS_SYMBOL)
        if (a.unpriced > 0) lost("an open trade has no live price right now.", Measure.DAY_PNL_PCT, Measure.WEEK_PNL_PCT, Measure.DRAWDOWN_PCT, Measure.OPEN_RISK_PCT, Measure.ADD_TO_LOSER)
        if (s.weekEquity <= 0) lost("what it was worth on Monday isn't known.", Measure.WEEK_PNL_PCT)
        fun pct(from: Double) = if (from > 0) (a.equity - from) / from * 100 else 0.0
        // The day starts with what the account was worth at midnight; before its first look today, with what it is worth now.
        val waitingToday = a.orders.filter { Math.floorDiv(it.createdMs, RuleCheck.DAY_MS) == today }
        fun since(ms: Long?) = ms?.let { (now - it) / 60_000.0 }
        var f = RuleFacts(
            nowMs = now, symbol = symbol, openTrades = open.size, openTradesSymbol = open.count { it.symbol == symbol },
            dayPnlPct = pct(a.dayStartEquity), weekPnlPct = pct(s.weekEquity), drawdownPct = if (a.peakEquity > 0) (max(a.peakEquity, a.equity) - a.equity) / max(a.peakEquity, a.equity) * 100 else 0.0,
            tradesDay = counts.trades + waitingToday.size, tradesDaySymbol = counts.tradesSymbol + waitingToday.count { it.symbol == symbol },
            lossesDay = counts.losses, lossStreak = counts.lossStreak, winStreak = counts.winStreak,
            minutesSinceLoss = since(counts.lastLossMs), minutesSinceLossSymbol = since(counts.lastLossSymbolMs), unknown = unknown,
        )
        if (order == null) return f
        val needs = rules.map { it.measure }.toSet()
        val perUnit = a.markets.associate { it.symbol to it.perUnit }
        val mine = perUnit[symbol]
        val risk = if (order.sl > 0 && mine != null) abs(order.entry - order.sl) * mine * order.lots else null
        if (order.sl > 0 && mine == null) lost("$symbol can't be valued right now.", Measure.RISK_PCT, Measure.OPEN_RISK_PCT)
        if (a.equity <= 0) lost("the account has nothing left in it.", Measure.RISK_PCT, Measure.OPEN_RISK_PCT)
        // A trade with no stop can lose everything, so it counts as the whole account.
        fun atStop(sym: String, buy: Boolean, volume: Double, from: Double, sl: Double): Double =
            if (sl <= 0) a.equity else perUnit[sym]?.let { max(0.0, (if (buy) from - sl else sl - from) * it * volume) }
                ?: 0.0.also { lost("an open trade on $sym can't be valued right now.", Measure.OPEN_RISK_PCT) }
        val held = open.sumOf { atStop(it.symbol, it.side.equals("buy", true), it.volume, it.entryPrice, it.sl) } + a.orders.sumOf { atStop(it.symbol, it.buy, it.volume, it.price, it.sl) }
        val q = PaperLogic.liveQuote(symbol, look.quotes, look.quotesMs)
        val pip = spec?.pipSize ?: 0.0
        if (q == null || pip <= 0) lost("$symbol has no live price right now.", Measure.SPREAD_PIPS)
        else if (q.note.contains("no spread", ignoreCase = true)) lost("the prices here come without a spread.", Measure.SPREAD_PIPS)
        val news = if (Measure.MINUTES_TO_NEWS in needs || Measure.MINUTES_TO_ALL_NEWS in needs) {
            val c = try { sources.calendar() } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
            if (c == null || !c.ok || c.stale) { lost("the news calendar can't be read right now.", Measure.MINUTES_TO_NEWS, Measure.MINUTES_TO_ALL_NEWS); null } else c.events
        } else null
        val currencies = currencies(symbol)
        fun nearest(highOnly: Boolean) = news?.filter { (!highOnly || it.importance.equals("high", true)) && (currencies == null || it.currency.uppercase() in currencies) }?.minOfOrNull { abs(it.timestamp - now / 1000.0) / 60 }
        val trends = rules.filter { it.measure == Measure.WITH_TREND && RuleCheck.covers(it.symbols, symbol) }.map { it.value.toInt() }.distinct().associateWith { h -> trend(symbol, h) }
        f = f.copy(
            buy = order.buy, lots = order.lots, hasStop = order.sl > 0, riskPct = risk?.takeIf { a.equity > 0 }?.let { it / a.equity * 100 },
            openRiskPct = if (a.equity > 0) (held + (risk ?: 0.0)) / a.equity * 100 else 0.0,
            rewardRisk = if (order.entry > 0 && order.sl > 0 && order.tp > 0 && order.entry != order.sl) abs(order.tp - order.entry) / abs(order.entry - order.sl) else null,
            spreadPips = if (q != null && pip > 0) (q.ask - q.bid) / pip else null,
            addingToLoser = open.any { it.symbol == symbol && it.side.equals("buy", true) == order.buy && (it.floatingPnl ?: 0.0) < 0 },
            minutesToNews = nearest(true), minutesToAllNews = nearest(false), trends = trends, unknown = unknown.toMap(),
        )
        return f
    }

    private suspend fun trend(symbol: String, hours: Int): Boolean? {
        val tf = when (hours) { 1 -> "H1"; 4 -> "H4"; 24 -> "D1"; else -> return null }
        val closes = try { sources.bars(symbol, tf, 200) } catch (e: CancellationException) { throw e } catch (_: Exception) { return null }
        return trendUp(closes.map { it.close })
    }

    private fun hold(s: RuleStanding, action: RuleAction, why: String): RuleStanding {
        val now = clock()
        val until = when (action) {
            RuleAction.StopForDay -> (Math.floorDiv(now, RuleCheck.DAY_MS) + 1) * RuleCheck.DAY_MS
            is RuleAction.Pause -> now + action.minutes * 60_000L
            else -> return s
        }
        // A longer hold already in force is kept.
        return if (s.until >= until && now < s.until) s else s.copy(until = until, why = why)
    }

    private fun started(r: TradeRule, s: RuleStanding): Int =
        s.steps[r.id]?.takeIf { it.day == Math.floorDiv(clock(), RuleCheck.DAY_MS) }?.firedMs?.size ?: 0

    /** Moves every rule with steps on. Answers where things then stand and the hold this set, if any. */
    private fun advance(rules: List<TradeRule>, look: PaperLook, from: RuleStanding, factsFor: (TradeRule) -> RuleFacts): Pair<RuleStanding, String?> {
        var s = from; var held: String? = null
        for (r in rules.filter { it.then.isNotEmpty() }) {
            val f = factsFor(r)
            val (done, fired) = RuleCheck.advance(r, s.steps[r.id] ?: StepsDone(), f)
            s = s.copy(steps = s.steps + (r.id to done))
            for ((link, action) in fired) {
                val why = if (link == 1) RuleCheck.refusal(r, f) else RuleCheck.stepMessage(r, link)
                when (action) {
                    RuleAction.StopForDay, is RuleAction.Pause -> { s = hold(s, action, why); held = why }
                    RuleAction.CloseTrades -> s = s.copy(toClose = s.toClose + look.account.positions.filter { RuleCheck.covers(r.symbols, it.symbol) }.associate { it.id to why })
                    RuleAction.Refuse -> Unit
                }
            }
        }
        return s to held
    }

    /** Why this new order may not go, or null. Throws [RuleUnread] when a rule can't be read at all. */
    suspend fun entry(order: RuleOrder, look: PaperLook, deals: List<CoreDeal>, spec: CoreSpec?): String? {
        val rules = rules()
        val s = withWeek(standing(), look, deals)
        if (rules.isEmpty()) { save(s); return null }
        if (clock() < s.until) return s.why
        val f = facts(rules, look, order.symbol, s, deals, order, spec)
        // A step that hangs on something unmeasurable can't be passed over either.
        rules.firstOrNull { r -> RuleCheck.applies(r, RuleMoment.ENTRY, f) && r.then.any { it.measure != null && it.measure in f.unknown } }?.let { r ->
            return "non-negotiable: \"${RuleCheck.describe(r)}\" can't be checked on this paper account, because ${f.unknown[r.then.first { it.measure in f.unknown }.measure]} Nothing was sent."
        }
        val (next, held) = advance(rules, look, s) { f }
        if (held != null) { save(next); return held }
        val no = RuleCheck.first(rules.filter { !(it.then.isNotEmpty() && it.action != RuleAction.Refuse && started(it, next) > 0) }, RuleMoment.ENTRY, f)
        // Only a rule really broken holds later trades; one that could not be measured just refuses this one.
        save(if (no != null && no.rule.measure !in f.unknown) hold(next, no.rule.action, no.message) else next)
        return no?.message
    }

    /** Why a waiting order may not be moved or have its stop and target changed, or null: the rules about the order itself, not about when or how often. */
    suspend fun moved(order: RuleOrder, look: PaperLook, deals: List<CoreDeal>, spec: CoreSpec?): String? {
        val rules = rules().filter { it.measure in OF_THE_ORDER }
        if (rules.isEmpty()) return null
        return RuleCheck.first(rules, RuleMoment.ENTRY, facts(rules, look, order.symbol, standing(), deals, order, spec))?.message
    }

    /** Why this trade's stop may not go to [sl], or null. */
    suspend fun stopChange(tradeId: Long, sl: Double, look: PaperLook): String? {
        val p = look.account.positions.firstOrNull { it.id == tradeId } ?: return null
        val rules = rules().filter { it.moment == RuleMoment.STOP_CHANGE }
        if (rules.isEmpty()) return null
        val buy = p.side.equals("buy", true)
        val f = RuleFacts(clock(), symbol = p.symbol, buy = buy, stopRemoved = p.sl > 0 && sl <= 0,
            stopFurther = p.sl > 0 && sl > 0 && (if (buy) sl < p.sl - 1e-9 else sl > p.sl + 1e-9))
        return RuleCheck.first(rules, RuleMoment.STOP_CHANGE, f)?.message
    }

    /** Where every rule stands for an order not yet placed. Writes nothing. */
    suspend fun status(order: RuleOrder, look: PaperLook, deals: List<CoreDeal>, spec: CoreSpec?): List<TicketRuleLine> {
        val rules = try { rules() } catch (e: RuleUnread) { return listOf(TicketRuleLine("unread", "Your rules", e.message.orEmpty(), true)) }
        val s = withWeek(standing(), look, deals); val now = clock()
        val lines = mutableListOf<TicketRuleLine>()
        if (now < s.until && rules.isNotEmpty()) lines += TicketRuleLine("latch", "A rule of yours has paused trading", "Paused by your rule until ${RuleCheck.clock((Math.floorMod(s.until / 60_000, 1440L)).toInt())} UTC", true)
        if (rules.isEmpty()) return lines
        val f = facts(rules, look, order.symbol, s, deals, order, spec)
        for (r in rules) {
            if (!RuleCheck.applies(r, RuleMoment.ENTRY, f)) continue
            val text = RuleCheck.describe(r); val done = started(r, s)
            if (r.then.isNotEmpty() && r.action != RuleAction.Refuse && done > 0) { lines += TicketRuleLine(r.id, text, "step $done of ${r.then.size + 1} reached today; starts over at the next trading day"); continue }
            val broken = RuleCheck.broken(r, f)
            lines += TicketRuleLine(r.id, text, if (broken) "would refuse: ${RuleCheck.refusal(r, f)}" else RuleCheck.standing(r, f), broken)
        }
        if (look.account.positions.isNotEmpty() || order.lots > 0) rules.firstOrNull { it.moment == RuleMoment.HOLDING && it.action == RuleAction.CloseTrades && RuleCheck.covers(it.symbols, order.symbol) }
            ?.let { lines += TicketRuleLine(it.id, RuleCheck.describe(it), "${RuleCheck.describe(it)}. On paper this is kept only while the app is open on this account.") }
        return lines
    }

    /** Once a minute while the account is on screen: steps that are due, and the trades a rule says to close now (id to why). */
    suspend fun upkeep(look: PaperLook, deals: List<CoreDeal>): Map<Long, String> {
        val rules = rules()
        var s = withWeek(standing(), look, deals)
        if (rules.any { it.then.isNotEmpty() }) {
            val bySymbol = rules.filter { it.then.isNotEmpty() }.associate { it.id to facts(rules, look, it.symbols.firstOrNull().orEmpty(), s, deals) }
            s = advance(rules, look, s) { bySymbol.getValue(it.id) }.first
        }
        val open = look.account.positions.associateBy { it.id }
        s = s.copy(toClose = s.toClose.filterKeys { it in open }, tries = s.tries.filterKeys { it in open })
        save(s)
        val out = s.toClose.toMutableMap()
        for (p in open.values) {
            val f = RuleFacts(clock(), symbol = p.symbol, buy = p.side.equals("buy", true))
            RuleCheck.first(rules, RuleMoment.HOLDING, f)?.takeIf { it.rule.action == RuleAction.CloseTrades }?.let { out.putIfAbsent(p.id, it.message) }
        }
        return out.filterKeys { (s.tries[it] ?: 0) < TRIES }
    }

    /** A close a rule asked for did not work. True once it is given up on. */
    fun closeFailed(id: Long): Boolean = standing().let { s ->
        val n = (s.tries[id] ?: 0) + 1
        save(s.copy(tries = s.tries + (id to n)))
        n >= TRIES
    }

    companion object {
        const val TRIES = 3
        private val OF_THE_ORDER = setOf(Measure.HAS_STOP, Measure.RISK_PCT, Measure.OPEN_RISK_PCT, Measure.REWARD_RISK, Measure.LOTS)

        /** Up when the 20-candle average is over the 50-candle one; null with too few candles to say. */
        fun trendUp(closes: List<Double>): Boolean? {
            if (closes.size < 60) return null
            fun ema(n: Int): Double { var v = closes.take(n).average(); val k = 2.0 / (n + 1); for (c in closes.drop(n)) v += (c - v) * k; return v }
            return ema(20) > ema(50)
        }

        private val MONEY = setOf("USD", "EUR", "GBP", "JPY", "AUD", "NZD", "CAD", "CHF", "CNY")
        private val METAL_OR_COIN = setOf("XAU", "XAG", "BTC", "ETH", "XPT", "XPD")

        /** The currencies whose news moves [symbol], or null when it isn't known and every release counts (calendar.rs). */
        fun currencies(symbol: String): Set<String>? {
            val s = symbol.uppercase().filter { it.isLetterOrDigit() }
            if (s.startsWith("GER") || s.startsWith("DE40")) return setOf("EUR", "USD")
            if (listOf("SP500", "US500", "SPX500", "NAS100", "US100", "USTEC", "US30").any { s.startsWith(it) }) return setOf("USD")
            if (s.startsWith("GOLD")) return setOf("USD")
            if (s.length < 6) return null
            val base = s.substring(0, 3); val quote = s.substring(3, 6)
            return when {
                quote !in MONEY -> null
                base in METAL_OR_COIN -> setOf(quote)
                base in MONEY -> setOf(base, quote)
                else -> null
            }
        }
    }
}
