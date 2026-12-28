package com.golddesk.mobile.ui

import android.content.SharedPreferences
import com.golddesk.mobile.data.TypedNumber
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.round

data class PaperPositionUi(
    val id: Long,
    val symbol: String,
    val side: String,
    val volume: Double,
    val entryPrice: Double,
    /** Missing while the market, or the rate into the account's currency, has no live price. */
    val markPrice: Double?,
    val sl: Double,
    val tp: Double,
    val floatingPnl: Double?,
    val marginUsed: Double = 0.0,
    val openedMs: Long = 0L,
    val comment: String = "",
)

/** An order that waits for its price: `buy_limit`, `buy_stop`, `sell_limit` or `sell_stop`. */
data class PaperOrderUi(
    val id: Long,
    val symbol: String,
    val kind: String,
    val volume: Double,
    val price: Double,
    val sl: Double,
    val tp: Double,
    val createdMs: Long = 0L,
    val comment: String = "",
) {
    val buy: Boolean get() = kind.startsWith("buy")
}

/** A market a paper account can trade now, and what one lot of it is worth there. */
data class PaperMarketUi(val symbol: String, val digits: Int, val contractSize: Double, val perUnit: Double)

data class PaperTradeUi(
    val id: Long,
    val symbol: String,
    val side: String,
    val volume: Double,
    val entryPrice: Double,
    val exitPrice: Double,
    val pnl: Double,
    val rMultiple: Double,
    val reason: String,
    val sl: Double = 0.0,
    val tp: Double = 0.0,
    val openedMs: Long = 0L,
    val closedMs: Long = 0L,
)

data class PaperAccountUi(
    val id: Long,
    val name: String,
    val currency: String,
    val startingBalance: Double,
    val balance: Double,
    val equity: Double,
    val floatingPnl: Double,
    val leverage: Int = 100,
    val marginUsed: Double = 0.0,
    val freeMargin: Double = 0.0,
    val marginLevelPct: Double = 0.0,
    val dailyDdPct: Double,
    val maxDdPct: Double,
    val profitPct: Double,
    val dailyDdLimitPct: Double,
    val maxDdLimitPct: Double,
    val profitTargetPct: Double,
    val status: String,
    val positions: List<PaperPositionUi>,
    val recentTrades: List<PaperTradeUi>,
    /** Highest equity so far, and equity at the start of [dayKey] (UTC): what the drawdowns count from. */
    val peakEquity: Double = startingBalance,
    val dayStartEquity: Double = startingBalance,
    val dayKey: Long = 0L,
    val orders: List<PaperOrderUi> = emptyList(),
    val markets: List<PaperMarketUi> = emptyList(),
    /**
     * Every trade closed at or after this is in [recentTrades]; 0 is all of them. Null from a hub that doesn't
     * say, which then doesn't know an order sent twice either.
     */
    val tradesSinceMs: Long? = null,
) {
    /** Open positions with no live price: equity leaves them out and no limit is judged. */
    val unpriced: Int get() = positions.count { it.floatingPnl == null }
}

data class PaperSymbolUi(
    val symbol: String,
    val bid: Double,
    val ask: Double,
    val contractSize: Double,
    val updatedMs: Long,
    /** What the quote really is when it is not the market's own bid and ask. */
    val note: String = "",
    val source: String = "",
) {
    val price: Double get() = (bid + ask) / 2
}

object PaperLogic {
    private val json = Json { ignoreUnknownKeys = true }

    fun parseList(raw: String): Pair<List<PaperAccountUi>, List<PaperSymbolUi>> {
        val root = json.parseToJsonElement(raw).jsonObject
        val accounts = root["accounts"]?.jsonArray?.mapNotNull { el ->
            val o = el.jsonObject
            val id = o["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
            val positions = o["positions"]?.jsonArray?.mapNotNull { pEl ->
                val po = pEl.jsonObject
                PaperPositionUi(
                    id = po["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    symbol = po["symbol"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    side = po["side"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    volume = po["volume"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    entryPrice = po["entry_price"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    markPrice = po["mark_price"]?.jsonPrimitive?.doubleOrNull,
                    sl = po["sl"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    tp = po["tp"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    floatingPnl = po["floating_pnl"]?.jsonPrimitive?.doubleOrNull,
                    marginUsed = po["margin_used"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    openedMs = po["opened_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
                    comment = po["comment"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                )
            }.orEmpty()
            val orders = o["orders"]?.jsonArray?.mapNotNull { oEl ->
                val oo = oEl.jsonObject
                PaperOrderUi(
                    id = oo["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    symbol = oo["symbol"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    kind = oo["kind"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    volume = oo["volume"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    price = oo["price"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    sl = oo["sl"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    tp = oo["tp"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    createdMs = oo["created_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
                    comment = oo["comment"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                )
            }.orEmpty()
            val markets = o["markets"]?.jsonArray?.mapNotNull { mEl ->
                val mo = mEl.jsonObject
                PaperMarketUi(
                    symbol = mo["symbol"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null,
                    digits = mo["digits"]?.jsonPrimitive?.intOrNull ?: return@mapNotNull null,
                    contractSize = mo["contract_size"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                    perUnit = mo["per_unit"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                )
            }.orEmpty()
            val trades = o["recent_trades"]?.jsonArray?.mapNotNull { tEl ->
                val to = tEl.jsonObject
                PaperTradeUi(
                    id = to["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    symbol = to["symbol"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    side = to["side"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    volume = to["volume"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    entryPrice = to["entry_price"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    exitPrice = to["exit_price"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    pnl = to["pnl"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    rMultiple = to["r_multiple"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    reason = to["reason"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    sl = to["sl"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    tp = to["tp"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                    openedMs = to["opened_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
                    closedMs = to["closed_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
                )
            }.orEmpty()
            val balance = o["balance"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
            val starting = o["starting_balance"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
            val equity = o["equity"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
            val marginUsed = o["margin_used"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            PaperAccountUi(
                id = id,
                name = o["name"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                currency = o["currency"]?.jsonPrimitive?.contentOrNull ?: "USD",
                startingBalance = starting,
                balance = balance,
                equity = equity,
                floatingPnl = o["floating_pnl"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                leverage = o["leverage"]?.jsonPrimitive?.intOrNull ?: 100,
                marginUsed = marginUsed,
                freeMargin = o["free_margin"]?.jsonPrimitive?.doubleOrNull ?: (equity - marginUsed),
                marginLevelPct = o["margin_level_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                dailyDdPct = o["daily_dd_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                maxDdPct = o["max_dd_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                profitPct = o["profit_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                dailyDdLimitPct = o["daily_dd_limit_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                maxDdLimitPct = o["max_dd_limit_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                profitTargetPct = o["profit_target_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                status = o["status"]?.jsonPrimitive?.contentOrNull ?: "active",
                positions = positions,
                recentTrades = trades,
                peakEquity = o["peak_equity"]?.jsonPrimitive?.doubleOrNull ?: max(starting, equity),
                dayStartEquity = o["day_start_equity"]?.jsonPrimitive?.doubleOrNull ?: equity,
                dayKey = o["day_number"]?.jsonPrimitive?.longOrNull ?: 0L,
                orders = orders,
                markets = markets,
                tradesSinceMs = o["trades_since_ms"]?.jsonPrimitive?.longOrNull,
            )
        }.orEmpty()
        val symbols = root["symbols"]?.jsonArray?.mapNotNull { sEl ->
            val so = sEl.jsonObject
            PaperSymbolUi(
                symbol = so["symbol"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null,
                bid = so["bid"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                ask = so["ask"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                contractSize = so["contract_size"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                updatedMs = so["updated_ms"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                note = so["note"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                source = so["source"]?.jsonPrimitive?.contentOrNull.orEmpty(),
            )
        }.orEmpty()
        return accounts to symbols
    }

    fun parsePublicQuotes(raw: String): List<PaperSymbolUi> = parseList(raw).second

    /** How long a quote counts as live, as on the hub. */
    private const val LIVE_FOR_MS = 5 * 60_000L
    private val QUOTED_IN = mapOf("USDJPY" to "JPY", "GBPJPY" to "JPY", "USDCAD" to "CAD", "GER40" to "EUR")

    /** The market's live quote. There is no price without one. */
    fun liveQuote(symbol: String, quotes: List<PaperSymbolUi>, now: Long = System.currentTimeMillis()): PaperSymbolUi? {
        val clean = symbol.trim().uppercase()
        return quotes.firstOrNull { it.symbol == clean && it.bid > 0.0 && it.ask >= it.bid && now - it.updatedMs <= LIVE_FOR_MS }
    }

    /** What one unit of [from] is worth in [to] at live rates, or null without them. */
    private fun rate(from: String, to: String, quotes: List<PaperSymbolUi>): Double? {
        if (from == to) return 1.0
        fun mid(s: String) = liveQuote(s, quotes)?.price
        fun usd(c: String): Double? = when (c) {
            "USD" -> 1.0
            "EUR" -> mid("EURUSD")
            "GBP" -> mid("GBPUSD")
            "JPY" -> mid("USDJPY")?.let { 1.0 / it }
            "CAD" -> mid("USDCAD")?.let { 1.0 / it }
            else -> null
        }
        return (usd(from) ?: return null) / (usd(to) ?: return null)
    }

    /** Account money one lot makes or loses per 1.0 of price, or null without live rates. */
    fun moneyPerUnit(symbol: String, currency: String, quotes: List<PaperSymbolUi>): Double? {
        val q = liveQuote(symbol, quotes) ?: return null
        return q.contractSize * (rate(QUOTED_IN[q.symbol] ?: "USD", currency, quotes) ?: return null)
    }

    /** The live quote and money per unit, or the plain reason there is none. */
    fun priced(symbol: String, currency: String, quotes: List<PaperSymbolUi>): Pair<PaperSymbolUi, Double> {
        val q = liveQuote(symbol, quotes) ?: error("$symbol has no live price right now. Try again when its market is open.")
        val perUnit = moneyPerUnit(symbol, currency, quotes) ?: error("No live rate into $currency right now, so $symbol can't be valued.")
        return q to perUnit
    }

    fun pnlFor(perUnit: Double, side: String, volume: Double, entry: Double, exit: Double): Double =
        round((if (side.equals("buy", true)) exit - entry else entry - exit) * perUnit * volume * 100.0) / 100.0

    fun marginFor(perUnit: Double, volume: Double, entry: Double, leverage: Int): Double =
        round(volume * perUnit * entry / leverage.coerceIn(1, 2000) * 100.0) / 100.0

    fun lotsForRisk(perUnit: Double, equity: Double, riskPct: Double, entry: Double, sl: Double): Double {
        val lossPerLot = abs(entry - sl) * perUnit
        if (equity <= 0.0 || riskPct <= 0.0 || lossPerLot <= 0.0) return 0.0
        return floor(equity * riskPct / 100.0 / lossPerLot * 100.0) / 100.0
    }

    /** How many decimals a market is priced in. */
    fun digits(symbol: String, contractSize: Double): Int = when (symbol) {
        "USDJPY", "GBPJPY", "XAGUSD" -> 3
        "US30", "NAS100", "SPX500", "GER40" -> 1
        else -> if (contractSize >= 100_000.0) 5 else 2
    }

    /** The markets that can be traded now: those with a live price and a live rate into the account's currency. */
    fun markets(currency: String, quotes: List<PaperSymbolUi>): List<PaperMarketUi> = quotes.mapNotNull { q ->
        moneyPerUnit(q.symbol, currency, quotes)?.let { PaperMarketUi(q.symbol, digits(q.symbol, q.contractSize), q.contractSize, it) }
    }

    /** A stop loses and a target wins, seen from [from]. Zero is none. */
    fun checkLevels(buy: Boolean, from: Double, sl: Double, tp: Double) {
        require(sl.isFinite() && tp.isFinite() && sl >= 0.0 && tp >= 0.0) { "The stop and target must be prices." }
        val (below, above) = if (buy) sl to tp else tp to sl
        require(!(below > 0.0 && below >= from || above > 0.0 && above <= from)) {
            if (buy) "For a buy, the stop goes below the price and the target above it." else "For a sell, the stop goes above the price and the target below it."
        }
    }

    /** Which waiting order a price makes, seen from where the market is. */
    fun waitingKind(buy: Boolean, price: Double, market: Double): String =
        if (buy) (if (price < market) "buy_limit" else "buy_stop") else if (price < market) "sell_stop" else "sell_limit"

    /** Whether the market is at a waiting order's price. Buys fill at the ask, sells at the bid. */
    fun reached(kind: String, price: Double, q: PaperSymbolUi): Boolean = when (kind) {
        "buy_limit" -> q.ask <= price
        "buy_stop" -> q.ask >= price
        "sell_limit" -> q.bid >= price
        else -> q.bid <= price
    }

    /** What a paper order asks for. A stop or target of 0 is none; [volume] 0 means sized by [riskPct]. */
    data class Order(val sl: Double, val tp: Double, val volume: Double, val riskPct: Double)

    /**
     * Reads the ticket: distances left empty are no stop and no target. [riskPct] null sizes by [lots].
     * Only sizing by risk needs a stop, because the size is worked out from it. Fails with the reason in words.
     */
    fun order(buy: Boolean, entry: Double, stop: String, target: String, riskPct: Double?, lots: String): Order {
        fun distance(typed: String, name: String): Double? =
            if (typed.isBlank()) null else requireNotNull(TypedNumber.read(typed)?.takeIf { it.isFinite() && it > 0 }) { "Enter the $name distance as a number, or leave it empty." }
        val s = distance(stop, "stop"); val t = distance(target, "target")
        require(riskPct == null || s != null) { "Sizing by risk needs a stop distance. Enter one, or choose Lots." }
        val volume = if (riskPct != null) 0.0 else requireNotNull(TypedNumber.read(lots)?.takeIf { it.isFinite() && it >= 0.01 && it <= 100 }) { "Enter a size from 0.01 to 100 lots." }
        val sl = if (s == null) 0.0 else if (buy) entry - s else entry + s
        val tp = if (t == null) 0.0 else if (buy) entry + t else entry - t
        require((s == null || sl > 0) && (t == null || tp > 0)) { "That distance is further than the price itself." }
        return Order(sl, tp, volume, riskPct ?: 0.0)
    }

    /** How many times the risk was made or lost; 0 for a trade that had no stop, because no risk was set. */
    fun rMultiple(buy: Boolean, entry: Double, exit: Double, sl: Double): Double {
        val risk = abs(entry - sl)
        return if (sl <= 0.0 || risk <= 0.0) 0.0 else round((if (buy) exit - entry else entry - exit) / risk * 100.0) / 100.0
    }

    /** A stop or target as it is read: "None" when there is none. */
    fun level(v: Double): String = if (v > 0) px(v) else "None"

    /** A price as its market writes it. */
    fun px(v: Double): String = (if (v < 10) "%.5f" else if (v < 1000) "%.3f" else "%.2f").format(v)
}

/**
 * Built-in local Anonymous Paper Practice store (zero sign-up, zero broker KYC).
 * Persisted privately on-device in SharedPreferences and marked live against public market quotes.
 */
class AnonymousPaperStore(private val prefs: SharedPreferences) {
    internal companion object {
        /** One for the whole app: the chart, the Paper desk and the Accounts sheet each hold a store over the same accounts. */
        private val LOCK = Any()
        const val TRADES_KEPT = 200
        private var lastId = 0L
        /** Two trades can close in the same millisecond; their numbers still differ. */
        private fun nextId(): Long { lastId = max(System.currentTimeMillis(), lastId + 1); return lastId }
    }

    // v2: practice before 30 Nov 2026 could fill at made-up prices, so it starts again from real ones.
    private val key = "gd_anon_paper_accounts_v2"

    private fun seedDefault(): List<PaperAccountUi> = listOf(PaperForm.fresh(1L, PaperForm()))

    private fun readRaw(): List<PaperAccountUi> {
        val raw = prefs.getString(key, null)
        if (raw.isNullOrBlank()) {
            val seeded = seedDefault()
            save(seeded)
            return seeded
        }
        return runCatching { PaperLogic.parseList(raw).first }.getOrNull()?.takeIf { it.isNotEmpty() } ?: seedDefault()
    }

    private fun save(accounts: List<PaperAccountUi>) {
        val root = buildJsonObject {
            put(
                "accounts",
                buildJsonArray {
                    accounts.forEach { a ->
                        add(
                            buildJsonObject {
                                put("id", a.id)
                                put("name", a.name)
                                put("currency", a.currency)
                                put("starting_balance", a.startingBalance)
                                put("balance", a.balance)
                                put("equity", a.equity)
                                put("floating_pnl", a.floatingPnl)
                                put("leverage", a.leverage)
                                put("margin_used", a.marginUsed)
                                put("free_margin", a.freeMargin)
                                put("margin_level_pct", a.marginLevelPct)
                                put("daily_dd_pct", a.dailyDdPct)
                                put("max_dd_pct", a.maxDdPct)
                                put("profit_pct", a.profitPct)
                                put("daily_dd_limit_pct", a.dailyDdLimitPct)
                                put("max_dd_limit_pct", a.maxDdLimitPct)
                                put("profit_target_pct", a.profitTargetPct)
                                put("peak_equity", a.peakEquity)
                                put("day_start_equity", a.dayStartEquity)
                                put("day_number", a.dayKey)
                                put("status", a.status)
                                put(
                                    "positions",
                                    buildJsonArray {
                                        a.positions.forEach { p ->
                                            add(
                                                buildJsonObject {
                                                    put("id", p.id)
                                                    put("symbol", p.symbol)
                                                    put("side", p.side)
                                                    put("volume", p.volume)
                                                    put("entry_price", p.entryPrice)
                                                    put("mark_price", p.markPrice)
                                                    put("sl", p.sl)
                                                    put("tp", p.tp)
                                                    put("floating_pnl", p.floatingPnl)
                                                    put("margin_used", p.marginUsed)
                                                    put("opened_ms", p.openedMs)
                                                    put("comment", p.comment)
                                                },
                                            )
                                        }
                                    },
                                )
                                put(
                                    "orders",
                                    buildJsonArray {
                                        a.orders.forEach { w ->
                                            add(
                                                buildJsonObject {
                                                    put("id", w.id)
                                                    put("symbol", w.symbol)
                                                    put("kind", w.kind)
                                                    put("volume", w.volume)
                                                    put("price", w.price)
                                                    put("sl", w.sl)
                                                    put("tp", w.tp)
                                                    put("created_ms", w.createdMs)
                                                    put("comment", w.comment)
                                                },
                                            )
                                        }
                                    },
                                )
                                put(
                                    "recent_trades",
                                    buildJsonArray {
                                        a.recentTrades.take(TRADES_KEPT).forEach { t ->
                                            add(
                                                buildJsonObject {
                                                    put("id", t.id)
                                                    put("symbol", t.symbol)
                                                    put("side", t.side)
                                                    put("volume", t.volume)
                                                    put("entry_price", t.entryPrice)
                                                    put("exit_price", t.exitPrice)
                                                    put("pnl", t.pnl)
                                                    put("r_multiple", t.rMultiple)
                                                    put("reason", t.reason)
                                                    put("sl", t.sl)
                                                    put("tp", t.tp)
                                                    put("opened_ms", t.openedMs)
                                                    put("closed_ms", t.closedMs)
                                                },
                                            )
                                        }
                                    },
                                )
                            },
                        )
                    }
                },
            )
        }
        prefs.edit().putString(key, root.toString()).apply()
    }

    private fun remark(accounts: List<PaperAccountUi>, quotes: List<PaperSymbolUi>): Pair<List<PaperAccountUi>, Boolean> {
        var mutated = false
        val out = accounts.map { a ->
            var balance = a.balance
            var status = a.status
            val open = mutableListOf<PaperPositionUi>()
            val trades = a.recentTrades.toMutableList()
            for (p in a.positions) {
                val q = PaperLogic.liveQuote(p.symbol, quotes)
                val perUnit = PaperLogic.moneyPerUnit(p.symbol, a.currency, quotes)
                if (q == null || perUnit == null) {
                    open.add(p.copy(markPrice = null, floatingPnl = null, marginUsed = 0.0))
                    continue
                }
                val buy = p.side.equals("buy", true)
                val mark = if (buy) q.bid else q.ask
                // A stop is filled at the price there is, a take profit at its own.
                val trigger: Pair<String, Double>? = when {
                    p.sl > 0.0 && (if (buy) mark <= p.sl else mark >= p.sl) -> "Stop Loss hit (live)" to mark
                    p.tp > 0.0 && (if (buy) mark >= p.tp else mark <= p.tp) -> "Take Profit hit (live)" to p.tp
                    else -> null
                }
                if (trigger != null) {
                    mutated = true
                    val (reason, exitPx) = trigger
                    val pnl = PaperLogic.pnlFor(perUnit, p.side, p.volume, p.entryPrice, exitPx)
                    val rMult = PaperLogic.rMultiple(buy, p.entryPrice, exitPx, p.sl)
                    balance = round((balance + pnl) * 100.0) / 100.0
                    trades.add(0, PaperTradeUi(nextId(), p.symbol, p.side, p.volume, p.entryPrice, exitPx, pnl, rMult, reason, p.sl, p.tp, p.openedMs, System.currentTimeMillis()))
                } else {
                    val floating = PaperLogic.pnlFor(perUnit, p.side, p.volume, p.entryPrice, mark)
                    val margin = PaperLogic.marginFor(perUnit, p.volume, p.entryPrice, a.leverage)
                    open.add(p.copy(markPrice = mark, floatingPnl = floating, marginUsed = margin))
                }
            }
            val floatingSum = round(open.sumOf { it.floatingPnl ?: 0.0 } * 100.0) / 100.0
            val equity = round((balance + floatingSum) * 100.0) / 100.0
            val marginUsed = round(open.sumOf { it.marginUsed } * 100.0) / 100.0
            val freeMargin = round((equity - marginUsed) * 100.0) / 100.0
            val marginLevel = if (marginUsed > 0.0) round((equity / marginUsed) * 10_000.0) / 100.0 else 0.0
            val priced = open.none { it.floatingPnl == null }
            val today = System.currentTimeMillis() / 86_400_000L
            val newDay = priced && a.dayKey != today
            val dayStart = if (newDay) equity else a.dayStartEquity
            val peak = if (priced) max(a.peakEquity, equity) else a.peakEquity
            if (newDay || peak > a.peakEquity) mutated = true
            fun down(from: Double) = if (from > 0.0) max(0.0, round((from - equity) / from * 10_000.0) / 100.0) else 0.0
            val dailyDd = if (priced) down(dayStart) else a.dailyDdPct
            val maxDd = if (priced) down(peak) else a.maxDdPct
            val profitPct = if (a.startingBalance > 0.0) round(((equity - a.startingBalance) / a.startingBalance) * 10_000.0) / 100.0 else 0.0
            if (priced && status == "active") {
                if ((a.dailyDdLimitPct > 0.0 && dailyDd >= a.dailyDdLimitPct) || (a.maxDdLimitPct > 0.0 && maxDd >= a.maxDdLimitPct)) {
                    status = "breached"
                    mutated = true
                } else if (a.profitTargetPct > 0.0 && profitPct >= a.profitTargetPct) {
                    status = "passed"
                    mutated = true
                }
            }
            a.copy(
                balance = balance,
                equity = equity,
                floatingPnl = floatingSum,
                marginUsed = marginUsed,
                freeMargin = freeMargin,
                marginLevelPct = marginLevel,
                dailyDdPct = dailyDd,
                maxDdPct = maxDd,
                peakEquity = peak,
                dayStartEquity = dayStart,
                dayKey = if (newDay) today else a.dayKey,
                profitPct = profitPct,
                status = status,
                positions = open,
                recentTrades = trades.take(TRADES_KEPT),
                markets = PaperLogic.markets(a.currency, quotes),
            )
        }
        return out to mutated
    }

    /**
     * Fills every waiting order whose price has come, at the live price. One
     * the account can no longer afford is dropped, as a broker would; one that
     * can't be judged without a price it needs keeps waiting.
     */
    private fun fill(marked: List<PaperAccountUi>, quotes: List<PaperSymbolUi>): Pair<List<PaperAccountUi>, Boolean> {
        var filled = false
        val out = marked.map { start ->
            var a = start
            if (a.status != "breached") for (w in a.orders.sortedBy { it.id }) {
                val q = PaperLogic.liveQuote(w.symbol, quotes) ?: continue
                if (!PaperLogic.reached(w.kind, w.price, q)) continue
                val perUnit = PaperLogic.moneyPerUnit(w.symbol, a.currency, quotes) ?: continue
                if (a.unpriced > 0) continue
                filled = true
                a = a.copy(orders = a.orders.filter { it.id != w.id })
                // A price that jumped past the stop or target fills all the same, and the next look closes it.
                val p = opened(q, if (w.buy) "buy" else "sell", w.volume, perUnit, a.leverage, w.sl, w.tp, w.comment)
                if (p.marginUsed <= a.freeMargin) a = remark(listOf(a.copy(positions = listOf(p) + a.positions)), quotes).first.single()
            }
            a
        }
        return out to filled
    }

    private fun opened(q: PaperSymbolUi, side: String, volume: Double, perUnit: Double, leverage: Int, sl: Double, tp: Double, comment: String): PaperPositionUi {
        val buy = side.equals("buy", true)
        val fill = if (buy) q.ask else q.bid; val mark = if (buy) q.bid else q.ask
        return PaperPositionUi(
            id = nextId(), symbol = q.symbol, side = side, volume = volume, entryPrice = fill, markPrice = mark, sl = sl, tp = tp,
            floatingPnl = PaperLogic.pnlFor(perUnit, side, volume, fill, mark), marginUsed = PaperLogic.marginFor(perUnit, volume, fill, leverage),
            openedMs = System.currentTimeMillis(), comment = comment.trim().take(120),
        )
    }

    fun list(quotes: List<PaperSymbolUi>): List<PaperAccountUi> = synchronized(LOCK) {
        val (marked, mutated) = remark(readRaw(), quotes)
        val (done, filled) = fill(marked, quotes)
        if (mutated || filled) save(done)
        done
    }

    fun create(form: PaperForm, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = synchronized(LOCK) {
        val cur = readRaw()
        require(cur.size < PaperForm.MOST) { PaperForm.FULL }
        save(cur + PaperForm.fresh((cur.maxOfOrNull { it.id } ?: 0L) + 1L, form))
        list(quotes)
    }

    /** Saves [form] over account [id]. A new balance or currency starts it again; anything else leaves its trades alone. */
    fun edit(id: Long, form: PaperForm, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = synchronized(LOCK) {
        save(readRaw().map { if (it.id == id) form.over(it) else it })
        list(quotes)
    }

    /** The last one stays: there is always an account to practise on. */
    fun remove(id: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = synchronized(LOCK) {
        val cur = readRaw()
        require(cur.size > 1) { "This is your only paper account. Add another before removing it." }
        save(cur.filter { it.id != id })
        prefs.edit().putString(rulesKey(id), null).apply()
        list(quotes)
    }

    private fun rulesKey(id: Long) = "gd_anon_paper_rules_$id"
    /** The account's own rules as they were saved; null when it never had any. They go when the account does. */
    fun rules(id: Long): String? = synchronized(LOCK) { prefs.getString(rulesKey(id), null) }
    /** Reads, changes and saves the rules in one step. When [edit] throws, nothing changed. */
    fun editRules(id: Long, edit: (String?) -> String): String = synchronized(LOCK) {
        check(readRaw().any { it.id == id }) { "This paper account is no longer there." }
        edit(rules(id)).also { prefs.edit().putString(rulesKey(id), it).apply() }
    }

    fun reset(id: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = synchronized(LOCK) {
        val next = readRaw().map { a ->
            if (a.id == id) {
                a.copy(
                    balance = a.startingBalance,
                    peakEquity = a.startingBalance,
                    dayStartEquity = a.startingBalance,
                    dayKey = 0L,
                    equity = a.startingBalance,
                    floatingPnl = 0.0,
                    marginUsed = 0.0,
                    freeMargin = a.startingBalance,
                    marginLevelPct = 0.0,
                    dailyDdPct = 0.0,
                    maxDdPct = 0.0,
                    profitPct = 0.0,
                    status = "active",
                    positions = emptyList(),
                    orders = emptyList(),
                )
            } else a
        }
        save(next)
        list(quotes)
    }

    /** What a new order became: a trade at once, or one that waits. */
    data class Made(val id: Long, val waits: Boolean, val price: Double)

    fun placeOrder(accountId: Long, symbol: String, side: String, riskPct: Double, sl: Double, tp: Double, quotes: List<PaperSymbolUi>, volume: Double = 0.0): List<PaperAccountUi> =
        place(accountId, symbol, side, riskPct, sl, tp, quotes, volume).first

    /** A trade at the live price, or with [price] an order that waits for it. */
    fun place(
        accountId: Long, symbol: String, side: String, riskPct: Double, sl: Double, tp: Double, quotes: List<PaperSymbolUi>,
        volume: Double = 0.0, price: Double? = null, comment: String = "",
    ): Pair<List<PaperAccountUi>, Made> = synchronized(LOCK) {
        val cur = list(quotes)
        val acct = cur.firstOrNull { it.id == accountId } ?: error("Paper account not found.")
        require(acct.status != "breached") { "This paper account has hit its loss limit. Reset it to trade it again." }
        val (q, perUnit) = PaperLogic.priced(symbol, acct.currency, quotes)
        require(acct.unpriced == 0) { "An open position has no live price right now, so free margin isn't known. Try again when its market is open." }
        val buy = side.equals("buy", true)
        val market = if (buy) q.ask else q.bid
        val at = price ?: market
        require(at.isFinite() && at > 0.0) { "The order needs a price." }
        require(price == null || price != market) { "That is the price now. Buy or sell at market instead." }
        PaperLogic.checkLevels(buy, at, sl, tp)
        // As it was sent, or refused: never moved into the range.
        require(volume <= 0.0 || volume < 0.01 || abs(volume * 100.0 - round(volume * 100.0)) < 1e-6) { "The size must go up in steps of 0.01 lots." }
        val vol = if (volume > 0.0) (if (volume < 0.01 - 1e-9) volume else round(volume * 100.0) / 100.0) else PaperLogic.lotsForRisk(perUnit, acct.equity, riskPct, at, sl)
        require(vol >= 0.01) { if (volume > 0.0) "The least you can enter is 0.01 lots." else "Stop distance too wide for that risk % on this balance." }
        require(vol <= 100.0) { if (volume > 0.0) "The most you can enter is 100 lots." else "That risk works out at ${"%.2f".format(vol)} lots. The most you can enter is 100 lots." }
        val marginReq = PaperLogic.marginFor(perUnit, vol, at, acct.leverage)
        require(marginReq <= acct.freeMargin) { "Insufficient free margin (${"%.2f".format(marginReq)} needed, ${"%.2f".format(acct.freeMargin)} free)." }
        val made: Made
        val next: PaperAccountUi
        if (price != null) {
            val w = PaperOrderUi(nextId(), q.symbol, PaperLogic.waitingKind(buy, at, market), vol, at, sl, tp, System.currentTimeMillis(), comment.trim().take(120))
            made = Made(w.id, true, at); next = acct.copy(orders = listOf(w) + acct.orders)
        } else {
            val p = opened(q, side, vol, perUnit, acct.leverage, sl, tp, comment)
            made = Made(p.id, false, p.entryPrice); next = acct.copy(positions = listOf(p) + acct.positions)
        }
        save(cur.map { if (it.id == accountId) next else it })
        list(quotes) to made
    }

    private fun change(accountId: Long, quotes: List<PaperSymbolUi>, edit: (PaperAccountUi) -> PaperAccountUi): List<PaperAccountUi> = synchronized(LOCK) {
        val cur = list(quotes)
        require(cur.any { it.id == accountId }) { "Paper account not found." }
        save(cur.map { if (it.id == accountId) edit(it) else it })
        list(quotes)
    }

    fun modifyOrder(accountId: Long, orderId: Long, price: Double, sl: Double, tp: Double, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = change(accountId, quotes) { a ->
        val w = requireNotNull(a.orders.firstOrNull { it.id == orderId }) { NOT_WAITING }
        require(price.isFinite() && price > 0.0) { "The order needs a price." }
        PaperLogic.checkLevels(w.buy, price, sl, tp)
        val q = PaperLogic.priced(w.symbol, a.currency, quotes).first
        require(!PaperLogic.reached(w.kind, price, q)) { "The price is already there, so the order would fill at once. Buy or sell at market instead." }
        a.copy(orders = a.orders.map { if (it.id == orderId) it.copy(price = price, sl = sl, tp = tp) else it })
    }

    fun cancelOrder(accountId: Long, orderId: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = change(accountId, quotes) { a ->
        require(a.orders.any { it.id == orderId }) { NOT_WAITING }
        a.copy(orders = a.orders.filter { it.id != orderId })
    }

    /** Moves a trade's stop and target; 0 takes one off. Only what is moved is checked, against where the trade would close now. */
    fun modifyPosition(accountId: Long, posId: Long, sl: Double, tp: Double, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = change(accountId, quotes) { a ->
        val p = requireNotNull(a.positions.firstOrNull { it.id == posId }) { NOT_OPEN }
        val movedSl = if (sl == p.sl) 0.0 else sl; val movedTp = if (tp == p.tp) 0.0 else tp
        if (movedSl != 0.0 || movedTp != 0.0) {
            val q = PaperLogic.priced(p.symbol, a.currency, quotes).first
            val buy = p.side.equals("buy", true)
            PaperLogic.checkLevels(buy, if (buy) q.bid else q.ask, movedSl, movedTp)
        }
        a.copy(positions = a.positions.map { if (it.id == posId) it.copy(sl = sl, tp = tp) else it })
    }

    fun moveToBe(accountId: Long, posId: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = change(accountId, quotes) { a ->
        val p = requireNotNull(a.positions.firstOrNull { it.id == posId }) { NOT_OPEN }
        val q = PaperLogic.priced(p.symbol, a.currency, quotes).first
        require(if (p.side.equals("buy", true)) q.bid > p.entryPrice else q.ask < p.entryPrice) { "This trade is not in profit, so its stop can't go to breakeven yet." }
        a.copy(positions = a.positions.map { if (it.id == posId) it.copy(sl = it.entryPrice) else it })
    }

    fun closePosition(accountId: Long, posId: Long, closePct: Double, reason: String, quotes: List<PaperSymbolUi>): List<PaperAccountUi> = change(accountId, quotes) { a ->
        val p = requireNotNull(a.positions.firstOrNull { it.id == posId }) { NOT_OPEN }
        val (q, perUnit) = PaperLogic.priced(p.symbol, a.currency, quotes)
        val buy = p.side.equals("buy", true)
        val exitPx = if (buy) q.bid else q.ask
        val pct = closePct.coerceIn(0.001, 100.0)
        val closeVol = if (pct >= 99.5) p.volume else floor(p.volume * pct + 1e-6).div(100.0).coerceAtLeast(0.01).coerceAtMost(p.volume)
        val remVol = round((p.volume - closeVol) * 100.0) / 100.0
        val pnl = PaperLogic.pnlFor(perUnit, p.side, closeVol, p.entryPrice, exitPx)
        val tr = PaperTradeUi(nextId(), p.symbol, p.side, closeVol, p.entryPrice, exitPx, pnl, PaperLogic.rMultiple(buy, p.entryPrice, exitPx, p.sl), reason, p.sl, p.tp, p.openedMs, System.currentTimeMillis())
        a.copy(
            balance = round((a.balance + pnl) * 100.0) / 100.0,
            positions = if (remVol >= 0.01) a.positions.map { if (it.id == posId) it.copy(volume = remVol) else it } else a.positions.filter { it.id != posId },
            recentTrades = (listOf(tr) + a.recentTrades).take(TRADES_KEPT),
        )
    }
}

private const val NOT_WAITING = "This order is no longer waiting."
private const val NOT_OPEN = "This trade is no longer open."
