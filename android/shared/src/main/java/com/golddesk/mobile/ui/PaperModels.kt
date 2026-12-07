package com.golddesk.mobile.ui

import android.content.SharedPreferences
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
import kotlin.math.min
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
)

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
        return min(100.0, floor(equity * riskPct / 100.0 / lossPerLot * 100.0) / 100.0)
    }

    /** A price as its market writes it. */
    fun px(v: Double): String = (if (v < 10) "%.5f" else if (v < 1000) "%.3f" else "%.2f").format(v)
}

/**
 * Built-in local Anonymous Paper Practice store (zero sign-up, zero broker KYC).
 * Persisted privately on-device in SharedPreferences and marked live against public market quotes.
 */
class AnonymousPaperStore(private val prefs: SharedPreferences) {
    // v2: practice before 30 Nov 2026 could fill at made-up prices, so it starts again from real ones.
    private val key = "gd_anon_paper_accounts_v2"

    private fun seedDefault(): List<PaperAccountUi> = listOf(
        PaperAccountUi(
            id = 1L,
            name = "Anonymous $10k Practice",
            currency = "USD",
            startingBalance = 10_000.0,
            balance = 10_000.0,
            equity = 10_000.0,
            floatingPnl = 0.0,
            leverage = 100,
            marginUsed = 0.0,
            freeMargin = 10_000.0,
            marginLevelPct = 0.0,
            dailyDdPct = 0.0,
            maxDdPct = 0.0,
            profitPct = 0.0,
            dailyDdLimitPct = 5.0,
            maxDdLimitPct = 10.0,
            profitTargetPct = 8.0,
            status = "active",
            positions = emptyList(),
            recentTrades = emptyList(),
        ),
    )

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
                                                },
                                            )
                                        }
                                    },
                                )
                                put(
                                    "recent_trades",
                                    buildJsonArray {
                                        a.recentTrades.take(40).forEach { t ->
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
                    val riskDist = abs(p.entryPrice - p.sl)
                    val rMult = if (riskDist > 0.0) {
                        round(((if (p.side.equals("buy", true)) exitPx - p.entryPrice else p.entryPrice - exitPx) / riskDist) * 100.0) / 100.0
                    } else 0.0
                    balance = round((balance + pnl) * 100.0) / 100.0
                    trades.add(0, PaperTradeUi(System.currentTimeMillis(), p.symbol, p.side, p.volume, p.entryPrice, exitPx, pnl, rMult, reason))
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
                recentTrades = trades.take(40),
            )
        }
        return out to mutated
    }

    fun list(quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
        val (marked, mutated) = remark(readRaw(), quotes)
        if (mutated) save(marked)
        return marked
    }

    fun create(name: String, balance: Double, leverage: Int, dailyDd: Double, maxDd: Double, quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
        val cur = readRaw()
        require(cur.size < 10) { "Maximum 10 anonymous demo accounts reached." }
        val bal = balance.coerceIn(100.0, 10_000_000.0)
        val lev = leverage.coerceIn(1, 2000)
        val nextId = (cur.maxOfOrNull { it.id } ?: 0L) + 1L
        val added = PaperAccountUi(
            id = nextId,
            name = name.ifBlank { "Anonymous Practice" },
            currency = "USD",
            startingBalance = bal,
            balance = bal,
            equity = bal,
            floatingPnl = 0.0,
            leverage = lev,
            marginUsed = 0.0,
            freeMargin = bal,
            marginLevelPct = 0.0,
            dailyDdPct = 0.0,
            maxDdPct = 0.0,
            profitPct = 0.0,
            dailyDdLimitPct = dailyDd.coerceIn(0.0, 50.0),
            maxDdLimitPct = maxDd.coerceIn(0.0, 90.0),
            profitTargetPct = 8.0,
            status = "active",
            positions = emptyList(),
            recentTrades = emptyList(),
        )
        val next = cur + added
        save(next)
        return list(quotes)
    }

    fun update(id: Long, balance: Double, leverage: Int, dailyDd: Double, maxDd: Double, quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
        val bal = balance.coerceIn(100.0, 10_000_000.0)
        val lev = leverage.coerceIn(1, 2000)
        val cur = list(quotes)
        require(cur.none { it.id == id && it.unpriced > 0 && it.balance != bal }) {
            "A position has no live price right now, so the balance can't be changed yet."
        }
        val next = cur.map { a ->
            if (a.id == id) {
                a.copy(
                    peakEquity = bal,
                    dayStartEquity = bal,
                    dayKey = 0L,
                    startingBalance = bal,
                    balance = bal,
                    leverage = lev,
                    dailyDdLimitPct = dailyDd.coerceIn(0.0, 50.0),
                    maxDdLimitPct = maxDd.coerceIn(0.0, 90.0),
                    status = "active",
                )
            } else a
        }
        save(next)
        return list(quotes)
    }

    fun reset(id: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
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
                )
            } else a
        }
        save(next)
        return list(quotes)
    }

    fun placeOrder(accountId: Long, symbol: String, side: String, riskPct: Double, sl: Double, tp: Double, quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
        val cur = list(quotes)
        val acct = cur.firstOrNull { it.id == accountId } ?: error("Paper account not found.")
        require(acct.status != "breached") { "PropGuard drawdown breached — reset account first." }
        val (q, perUnit) = PaperLogic.priced(symbol, acct.currency, quotes)
        require(acct.unpriced == 0) { "An open position has no live price right now, so free margin isn't known. Try again when its market is open." }
        val (bid, ask) = q.bid to q.ask
        val fill = if (side.equals("buy", true)) ask else bid
        val vol = PaperLogic.lotsForRisk(perUnit, acct.equity, riskPct, fill, sl)
        require(vol >= 0.01) { "Stop distance too wide for that risk % on this balance." }
        val marginReq = PaperLogic.marginFor(perUnit, vol, fill, acct.leverage)
        require(marginReq <= acct.freeMargin) { "Insufficient free margin (${"%.2f".format(marginReq)} needed, ${"%.2f".format(acct.freeMargin)} free)." }
        val pos = PaperPositionUi(
            id = System.currentTimeMillis(),
            symbol = q.symbol,
            side = side,
            volume = vol,
            entryPrice = fill,
            markPrice = if (side.equals("buy", true)) bid else ask,
            sl = sl,
            tp = tp,
            floatingPnl = PaperLogic.pnlFor(perUnit, side, vol, fill, if (side.equals("buy", true)) bid else ask),
            marginUsed = marginReq,
        )
        val next = cur.map { if (it.id == accountId) it.copy(positions = listOf(pos) + it.positions) else it }
        save(next)
        return list(quotes)
    }

    fun moveToBe(accountId: Long, posId: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
        val next = readRaw().map { a ->
            if (a.id == accountId) a.copy(positions = a.positions.map { p -> if (p.id == posId) p.copy(sl = p.entryPrice) else p }) else a
        }
        save(next)
        return list(quotes)
    }

    fun closePosition(accountId: Long, posId: Long, closePct: Double, reason: String, quotes: List<PaperSymbolUi>): List<PaperAccountUi> {
        val cur = readRaw()
        val next = cur.map { a ->
            if (a.id != accountId) return@map a
            val p = a.positions.firstOrNull { it.id == posId } ?: return@map a
            val (q, perUnit) = PaperLogic.priced(p.symbol, a.currency, quotes)
            val (bid, ask) = q.bid to q.ask
            val exitPx = if (p.side.equals("buy", true)) bid else ask
            val frac = closePct.coerceIn(10.0, 100.0) / 100.0
            val closeVol = if (frac >= 0.99) p.volume else max(0.01, floor(p.volume * frac * 100.0) / 100.0)
            val remVol = round((p.volume - closeVol) * 100.0) / 100.0
            val pnl = PaperLogic.pnlFor(perUnit, p.side, closeVol, p.entryPrice, exitPx)
            val riskDist = abs(p.entryPrice - p.sl)
            val rMult = if (riskDist > 0.0) {
                round(((if (p.side.equals("buy", true)) exitPx - p.entryPrice else p.entryPrice - exitPx) / riskDist) * 100.0) / 100.0
            } else 0.0
            val tr = PaperTradeUi(System.currentTimeMillis(), p.symbol, p.side, closeVol, p.entryPrice, exitPx, pnl, rMult, reason)
            val nextPositions = if (remVol >= 0.01) a.positions.map { if (it.id == posId) it.copy(volume = remVol) else it } else a.positions.filter { it.id != posId }
            a.copy(
                balance = round((a.balance + pnl) * 100.0) / 100.0,
                positions = nextPositions,
                recentTrades = (listOf(tr) + a.recentTrades).take(40),
            )
        }
        save(next)
        return list(quotes)
    }
}
