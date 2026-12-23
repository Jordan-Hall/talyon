package com.golddesk.mobile.paper

import com.golddesk.mobile.data.AccountInUse
import com.golddesk.mobile.data.BrokerResult
import com.golddesk.mobile.data.Capabilities
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreDeal
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreEvent
import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.EngineStatus
import com.golddesk.mobile.data.LocalDesk
import com.golddesk.mobile.data.PriceAlertWords
import com.golddesk.mobile.data.RulebookWords
import com.golddesk.mobile.data.TicketRuleStatus
import com.golddesk.mobile.data.TodayState
import com.golddesk.mobile.hub.RuleBookSide
import com.golddesk.mobile.hub.RuleOp
import com.golddesk.mobile.hub.RuleSync
import com.golddesk.mobile.ui.PaperLogic
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.round

/** Market data and drawings for the chart: nothing in it can trade. */
internal interface PaperMarketData {
    suspend fun bars(symbol: String, tf: String, count: Int, before: Long?): List<CoreBar>
    /** The MT5 account's engine when it answers, for what it only reads or works out; null without one. */
    fun engine(): CoreClient?
    /** The names its broker uses. */
    fun engineSymbols(): Collection<String>
}

/**
 * A paper account behind the same requests as an MT5 engine, so the chart,
 * Trades and the order ticket work on it unchanged. It holds one account and
 * can reach no other: orders go to [book] and nowhere else, and a request it
 * does not know is refused, never passed on.
 */
internal class PaperDesk(
    private val book: PaperBook,
    startName: String,
    private val rules: PaperRules,
    private val market: PaperMarketData,
    private val keep: Keep,
    private val clock: () -> Long = System::currentTimeMillis,
    private val pause: suspend (Long) -> Unit = { com.golddesk.mobile.engine.visibleDelay(it) },
    /** The short wait before an order is sent again. It runs on with the app out of sight: nothing else can be sent meanwhile. */
    private val wait: suspend (Long) -> Unit = { kotlinx.coroutines.delay(it) },
) : LocalDesk {
    override val key: String = book.key
    override var name: String = startName; private set
    override val words: String get() = "$name, a paper account. Pretend money"

    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; explicitNulls = false; isLenient = true }
    /** One order or change at a time: the second reads what the first left. */
    private val one = Mutex()
    private var closingUnread = false
    private val specs = java.util.concurrent.ConcurrentHashMap<String, CoreSpec>()
    private val onChart = java.util.concurrent.ConcurrentHashMap<Pair<String, String>, Long>()
    private val login = key.substringAfter(':').toLongOrNull() ?: 0L
    private val server = if (key.startsWith("paper-phone")) "Paper on this phone" else "Paper"

    // ---- reading --------------------------------------------------------------

    private suspend fun look(): PaperLook = book.read().also { l ->
        name = l.account.name.ifBlank { name }
        for (m in l.account.markets) {
            val q = PaperLogic.liveQuote(m.symbol, l.quotes, l.quotesMs) ?: continue
            val point = 10.0.pow(-m.digits)
            specs[m.symbol] = CoreSpec(m.symbol, m.digits, point, point, m.perUnit * point, 0.01, 0.01, 100.0, m.contractSize, 0, 0,
                PaperLogic.marginFor(m.perUnit, 1.0, q.price, l.account.leverage), q.price)
        }
    }

    private fun state(l: PaperLook): CoreState {
        val a = l.account
        val quotes = if (l.quotesMs <= 0) emptyMap() else a.markets.mapNotNull { m -> PaperLogic.liveQuote(m.symbol, l.quotes, l.quotesMs)?.let { m.symbol to CoreTick(m.symbol, l.quotesMs, it.bid, it.ask) } }.toMap()
        return CoreState(
            login = login, server = server, accountMode = "demo", serverUtcOffsetSeconds = 0, currency = a.currency, balance = a.balance, equity = a.equity,
            margin = a.marginUsed, marginFree = a.freeMargin, marginLevel = a.marginLevelPct,
            positions = a.positions.map { CorePosition(it.id, it.symbol, it.side.lowercase(), it.volume, it.entryPrice, it.sl, it.tp, it.floatingPnl ?: 0.0, timeOpen = it.openedMs / 1000, comment = Tag.off(it.comment)) },
            orders = a.orders.map { CoreOrder(ORDERS + it.id, it.symbol, it.kind, it.volume, it.price, it.sl, it.tp, it.createdMs / 1000, comment = Tag.off(it.comment)) },
            specs = specs.toMap(), quotes = quotes, timestampMs = clock(),
            // Nothing trades a paper account by itself, so there is nothing to arm: your own orders always go.
            engine = EngineStatus(engineId = key, armed = true, transport = "paper", transportUp = true, capabilities = Capabilities(true, true, true, true)),
            today = TodayState(startEquity = a.dayStartEquity, equity = listOf(a.dayStartEquity, a.equity), lossLimitPct = a.dailyDdLimitPct, lossLimitAll = a.dailyDdLimitPct > 0),
        )
    }

    /** Closed trades and the openings of open ones, as a broker lists them. Parts of one trade share its number. */
    private fun deals(l: PaperLook): List<CoreDeal> {
        val a = l.account; val out = mutableListOf<CoreDeal>()
        data class One(val opened: Long, val symbol: String, val side: String)
        val parts = a.recentTrades.groupBy { One(it.openedMs, it.symbol, it.side.lowercase()) }.toMutableMap()
        fun entry(id: Long, o: One, volume: Double, price: Double, comment: String) = CoreDeal(id, id, id, o.symbol, o.side, "in", volume, price, time = o.opened / 1000, comment = comment)
        fun exits(id: Long, o: One) = parts.remove(o).orEmpty().map { t ->
            CoreDeal(EXITS + t.id, EXITS + t.id, id, o.symbol, if (o.side == "buy") "sell" else "buy", "out", t.volume, t.exitPrice, t.pnl, time = t.closedMs / 1000, comment = t.reason)
        }
        for (p in a.positions) {
            val o = One(p.openedMs, p.symbol, p.side.lowercase()); val done = exits(p.id, o)
            out += entry(p.id, o, p.volume + done.sumOf { it.volume }, p.entryPrice, Tag.off(p.comment)); out += done
        }
        for ((o, list) in parts.toMap()) {
            val id = CLOSED + list.minOf { it.id }
            out += entry(id, o, list.sumOf { it.volume }, list.first().entryPrice, ""); out += exits(id, o)
        }
        return out.sortedBy { it.time }
    }

    override fun events(): Flow<CoreEvent> = flow {
        var round = 0
        while (true) {
            val l = look()
            emit(CoreEvent("snapshot", json.encodeToJsonElement(CoreState.serializer(), state(l)) as JsonObject))
            if (round % 2 == 0) for ((what, asked) in onChart) {
                if (clock() - asked > CHART_FOR_MS) { onChart.remove(what); continue }
                val live = try { market.bars(what.first, what.second, 3, null) } catch (e: CancellationException) { throw e } catch (_: Exception) { emptyList() }
                for (b in live) emit(CoreEvent("bar", buildJsonObject { put("symbol", what.first); put("tf", what.second); put("bar", json.encodeToJsonElement(CoreBar.serializer(), b)) }))
            }
            if (round % 24 == 0) for (note in keepRules()) emit(CoreEvent("warning", buildJsonObject { put("message", note) }))
            round++
            pause(2_500)
        }
    }

    /** What the trader's rules ask for on their own: holding rules and the steps of a rule. */
    private suspend fun keepRules(): List<String> = one.withLock {
        val l = look(); val said = mutableListOf<String>()
        val close = try { rules.upkeep(l, deals(l)) } catch (e: CancellationException) { throw e } catch (_: Exception) {
            // Said once, and again only after they could be read in between.
            if (!closingUnread) said += "Your rules can't be read right now, so none that close trades are being kept on $name."
            closingUnread = true
            return@withLock said
        }
        closingUnread = false
        for ((id, why) in close) {
            val p = l.account.positions.firstOrNull { it.id == id } ?: continue
            try { withContext(NonCancellable) { book.close(id, 100.0, "Closed by your rule") }; said += "Closed ${p.symbol} on $name: $why" }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { if (rules.closeFailed(id)) said += "Your rule says close ${p.symbol} on $name, and it could not be closed. Close it yourself." }
        }
        said
    }

    // ---- requests -------------------------------------------------------------

    override suspend fun answer(method: String, pathAndQuery: String, body: String?): String {
        val path = pathAndQuery.substringBefore('?')
        val query = pathAndQuery.substringAfter('?', "").split('&').filter { it.contains('=') }
            .associate { it.substringBefore('=') to java.net.URLDecoder.decode(it.substringAfter('='), "UTF-8") }
        fun sent(): JsonObject = body?.let { json.parseToJsonElement(it) as? JsonObject } ?: throw CoreError(400, "invalid", "The request could not be read.")
        return when ("$method $path") {
            "GET /state" -> json.encodeToString(CoreState.serializer(), state(reading { look() }))
            "GET /deals" -> {
                val from = query["from"]?.toLongOrNull() ?: 0L; val to = query["to"]?.toLongOrNull() ?: Long.MAX_VALUE
                json.encodeToString(ListSerializer(CoreDeal.serializer()), reading { deals(look()) }.filter { it.time in from..to })
            }
            "GET /bars" -> {
                val symbol = query["symbol"].orEmpty(); val tf = query["tf"].orEmpty(); val before = query["before"]?.toLongOrNull()
                if (before == null) onChart[symbol to tf] = clock()
                // The bars this account has stored itself: none. The caller then takes the market's own.
                json.encodeToString(ListSerializer(CoreBar.serializer()), if (query["stored"] == "true") emptyList() else market.bars(symbol, tf, query["count"]?.toIntOrNull() ?: 500, before))
            }
            "GET /settings" -> buildJsonObject { put("symbols", JsonArray(specs.keys.sorted().map(::JsonPrimitive))) }.toString()
            "GET /signals" -> "{}"
            "GET /rulebook" -> if (query["own"] == "true") ownRules { book.rulebook(clock()) } else buildJsonObject {
                put("rules", JsonArray(ruled { rules.raw() }.map { r -> buildJsonObject { put("rule", r); put("text", RuleCheck.describe(ruled { TradeRule.read(r) })) } })); put("now_ms", clock())
            }.toString()
            "POST /rulebook/status" -> sent().let { o ->
                val symbol = o.text("symbol"); val buy = o.text("side") == "buy"; val l = reading { look() }
                val q = PaperLogic.liveQuote(symbol, l.quotes, l.quotesMs)
                json.encodeToString(TicketRuleStatus.serializer(), TicketRuleStatus(rules.status(RuleOrder(symbol, buy, o.num("lots"), q?.let { if (buy) it.ask else it.bid } ?: 0.0, o.num("sl"), o.num("tp")), l, deals(l), specs[symbol])))
            }
            "POST /rulebook/rules" -> RuleBookEdit.named(sent()).let { r -> ownRules { book.changeRules(RuleOp.Add(r), clock()) } }
            "POST /watch" -> { market.engine()?.let { e -> runCatching { pass(e, method, pathAndQuery, body) } }; "{}" }
            "POST /mutate", "POST /one-click" -> sent().let { o -> result(settle(o.text("client_mutation_id"), o["command"] as? JsonObject ?: throw CoreError(400, "invalid", "The order could not be read."))) }
            "POST /execution/trade-action" -> sent().let { o -> result(settle(o.text("mutation_id"), action(o))) }
            "POST /orders/batch" -> batch(sent())
            else -> if (path.startsWith("/rulebook/") && method in setOf("PUT", "DELETE")) {
                val id = java.net.URLDecoder.decode(path.substringAfterLast('/').replace("+", "%2B"), "UTF-8")
                val op = when ("$method ${path.substringBeforeLast('/')}") {
                    "PUT /rulebook/rules" -> RuleOp.Change(id, sent()); "DELETE /rulebook/rules" -> RuleOp.Remove(id); "DELETE /rulebook/pending" -> RuleOp.Cancel(id)
                    else -> throw CoreError(404, "not_on_paper", "That isn't available on a paper account.")
                }
                ownRules { book.changeRules(op, clock()) }
            }
            else if (method == "POST" && path.startsWith("/positions/") && path.endsWith("/flip")) reverse(path.split('/')[2].toLongOrNull() ?: 0L)
            else if (reads(method, path)) {
                val engine = market.engine()
                if (engine == null && path.startsWith("/drawings")) lines(method, path, query["symbol"], body)
                else pass(engine ?: throw CoreError(404, "no_engine", "This needs your MT5 account connected."), method, pathAndQuery, body)
            }
                else throw CoreError(404, "not_on_paper", "That isn't available on a paper account.")
        }
    }

    private suspend fun <T> reading(work: suspend () -> T): T = try { work() } catch (e: PaperRefused) { throw CoreError(404, "gone", e.message.orEmpty()) }
    private inline fun <T> ruled(work: () -> T): T = try { work() } catch (e: RuleUnread) { throw CoreError(422, "rules_unread", e.message.orEmpty()) }

    /** The rules kept with this account alone, as the engine shows an MT5 account's. One this app can't read is still listed, so it can be taken off. */
    private suspend fun ownRules(work: suspend () -> RuleBookSide): String {
        val side = try { withContext(NonCancellable) { one.withLock { work() } } }
            catch (e: PaperRefused) { throw CoreError(400, "invalid", e.message.orEmpty()) }
            catch (e: RuleSync.Unreadable) { throw CoreError(422, "rules_unread", e.message.orEmpty()) }
            catch (e: CancellationException) { throw e }
            catch (e: IllegalStateException) { throw CoreError(504, "uncertain", e.message.orEmpty()) }
        fun words(rule: JsonObject): String = try { RuleCheck.describe(TradeRule.read(rule)) } catch (_: RuleUnread) { "A rule this app can't read. Orders are refused while it is on" }
        fun links(text: String) = JsonArray(RulebookWords.links(text).map(::JsonPrimitive))
        val resets = (Math.floorDiv(clock(), RuleCheck.DAY_MS) + 1) * RuleCheck.DAY_MS
        return buildJsonObject {
            put("rules", JsonArray(side.rules.map { r ->
                val text = words(r)
                buildJsonObject {
                    put("rule", r); put("text", text); put("free_until_ms", RuleBookEdit.since(r) + RuleBookEdit.WAIT_MS); put("links", links(text))
                    if ((r["then"] as? JsonArray)?.isNotEmpty() == true) put("progress", buildJsonObject {
                        val fired = rules.stepsToday(RuleSync.id(r))
                        put("fired", fired.size); put("fired_ms", JsonArray(fired.map(::JsonPrimitive))); put("resets_ms", resets)
                    })
                }
            }))
            put("pending", JsonArray(side.pending.map { c ->
                val to = c["to"] as? JsonObject; val text = to?.let(::words)
                buildJsonObject {
                    put("id", RuleSync.id(c)); put("requested_ms", RuleBookEdit.long(c, "requested_ms")); put("effective_ms", RuleBookEdit.long(c, "effective_ms"))
                    if (to != null && text != null) { put("to", to); put("text", text); put("links", links(text)) }
                }
            }))
            put("now_ms", clock())
        }.toString()
    }

    /** With no MT5 engine to keep them, lines drawn on the chart are kept on this phone. */
    private fun lines(method: String, path: String, symbol: String?, body: String?): String = synchronized(this) {
        val all = keep.get("drawings")?.let { runCatching { json.parseToJsonElement(it) as? JsonArray }.getOrNull() }.orEmpty().filterIsInstance<JsonObject>()
        fun save(next: List<JsonObject>) = keep.put("drawings", JsonArray(next).toString())
        when (method) {
            "GET" -> JsonArray(all.filter { symbol == null || it.text("symbol") == symbol }).toString()
            "DELETE" -> { save(all.filter { it.text("id") != path.substringAfterLast('/') }); "{}" }
            else -> {
                val sent = body?.let { json.parseToJsonElement(it) as? JsonObject } ?: throw CoreError(400, "invalid", "The line could not be read.")
                val line = if (sent.text("id").isNotEmpty()) sent else JsonObject(sent + ("id" to JsonPrimitive(java.util.UUID.randomUUID().toString())))
                save(all.filter { it.text("id") != line.text("id") } + line); line.toString()
            }
        }
    }

    /** What the MT5 account's engine may be asked for on a paper chart: reading, working out, and the trader's own lines and price alerts. */
    private fun reads(method: String, path: String): Boolean = when (method) {
        "GET" -> path in setOf("/calendar", "/calendar/events", "/markup", "/market-read", "/drawings", "/alerts", "/chart/studies/catalogue", "/studies/catalog", "/pine/examples", "/strategies/library")
        "POST" -> path in setOf("/chart/studies", "/chart/profile", "/studies/compute", "/scripts/run", "/pine/run", "/pine/backtest", "/replay/synced-htf", "/assistant/read", "/drawings", "/alerts", "/rulebook/read", "/rulebook/clarify")
        "PUT" -> path == "/drawings" || path.startsWith("/drawings/") || path.startsWith("/alerts/")
        "DELETE" -> path.startsWith("/drawings/") || path.startsWith("/alerts/")
        else -> false
    }

    /** Asks the engine under its broker's name for the market, and gives the answer back under this account's. */
    private suspend fun pass(engine: CoreClient, method: String, pathAndQuery: String, body: String?): String {
        val names = mutableMapOf<String, String>()
        val known = market.engineSymbols()
        fun theirs(s: String): String = PaperSymbols.match(s, known)?.also { names[it] = s } ?: s
        fun rename(el: JsonElement, to: (String) -> String): JsonElement = when (el) {
            is JsonObject -> JsonObject(el.mapValues { (k, v) ->
                if (k == "symbol" && v is JsonPrimitive && v.isString) JsonPrimitive(to(v.content))
                else if (k == "symbols" && v is JsonArray) JsonArray(v.map { if (it is JsonPrimitive && it.isString) JsonPrimitive(to(it.content)) else it })
                else rename(v, to)
            })
            is JsonArray -> JsonArray(el.map { rename(it, to) })
            else -> el
        }
        val path = pathAndQuery.substringBefore('?')
        val query = pathAndQuery.substringAfter('?', "").split('&').filter { it.isNotEmpty() }.joinToString("&") { part ->
            if (part.startsWith("symbol=")) "symbol=" + java.net.URLEncoder.encode(theirs(java.net.URLDecoder.decode(part.substringAfter('='), "UTF-8")), "UTF-8") else part
        }
        val out = engine.forward(method, if (query.isEmpty()) path else "$path?$query", body?.let { rename(json.parseToJsonElement(it), ::theirs).toString() })
        return if (names.isEmpty() || names.all { it.key == it.value }) out
            else runCatching { rename(json.parseToJsonElement(out)) { names[it] ?: it }.toString() }.getOrDefault(out)
    }

    // ---- orders and changes ---------------------------------------------------

    /** One request, kept so that asking again finds its outcome and never does it twice. */
    @Serializable
    private data class Receipt(val id: String, val command: String, val sentMs: Long, val answer: BrokerResult? = null, val volumeBefore: Double = 0.0,
        /** When it was sent again under the same number, if it was. */
        val againMs: Long = 0)

    private fun receipts(): List<Receipt> = keep.get("receipts:$key")?.let { runCatching { json.decodeFromString(ListSerializer(Receipt.serializer()), it) }.getOrNull() }.orEmpty()
    private fun note(r: Receipt) = keep.put("receipts:$key", json.encodeToString(ListSerializer(Receipt.serializer()), (receipts().filter { it.id != r.id } + r).takeLast(200)))
    private fun result(r: BrokerResult) = json.encodeToString(BrokerResult.serializer(), r)
    private fun no(why: String) = BrokerResult(ok = false, error = why)

    /** Does [command] once under [id]. Runs to its end even when the screen that asked is gone. */
    private suspend fun settle(id: String, command: JsonObject): BrokerResult = withContext(NonCancellable) { one.withLock { send(id, command) } }

    /** [settle], for a caller that already holds the account. */
    private suspend fun send(id: String, command: JsonObject): BrokerResult {
        if (id.isBlank()) return no("The order had no number, so it was not sent.")
        receipts().firstOrNull { it.id == id }?.let { past ->
            if (past.command != command.toString()) return no("This number was used for another order, so it was not sent.")
            return past.answer ?: lookUp(past)
        }
        val l = try { look() } catch (e: PaperRefused) { return no(e.message.orEmpty()) } catch (_: Exception) { return no("The paper account did not answer, so nothing was sent. Try again.") }
        val step = try { ready(command, l) } catch (e: RuleUnread) { return no(e.message.orEmpty()) } catch (e: PaperRefused) { return no(e.message.orEmpty()) }
            catch (_: Exception) { return no("Your rules could not be checked, so nothing was sent. Try again.") }
        val ticket = command.long("ticket")
        val receipt = Receipt(id, command.toString(), clock(), volumeBefore = l.account.positions.firstOrNull { it.id == ticket }?.volume ?: 0.0)
        note(receipt)
        val answer = try { step(id) }
            catch (e: PaperRefused) { no(e.message.orEmpty()) }
            catch (_: Exception) { return again(receipt, command) }
        note(receipt.copy(answer = answer))
        return answer
    }

    /**
     * An order whose answer was lost. An account that knows orders by their number is asked again under the same
     * one, which places nothing twice; it is checked afresh first, because a price that moved could have made it
     * another kind of order. Anything else is looked up and never sent again.
     */
    private suspend fun again(first: Receipt, command: JsonObject): BrokerResult {
        var r = first
        if (command.text("type") in setOf("market", "pending")) for (gap in listOf(600L, 1_200L)) {
            wait(gap)
            if (clock() - first.sentMs > AGAIN_MS) break
            val l = try { look() } catch (_: Exception) { break }
            if (l.account.tradesSinceMs == null) break
            tagged(r, l)?.let { note(r.copy(answer = it)); return it }
            val step = try { ready(command, l) } catch (_: Exception) { break }
            r = r.copy(againMs = clock()); note(r)
            // A no now may only mean the first one is still on its way, so the account has the last word.
            val answer = try { step(r.id) } catch (_: PaperRefused) { break } catch (_: Exception) { continue }
            note(r.copy(answer = answer))
            return answer
        }
        return lookUp(r)
    }

    /** What the account itself says now about an answer that never came. */
    private suspend fun lookUp(r: Receipt): BrokerResult {
        val unsure = CoreError(504, "uncertain", "The paper account has not confirmed this yet.")
        val l = try { look() } catch (_: Exception) { throw unsure }
        val answer = found(r, l) ?: if (clock() - maxOf(r.sentMs, r.againMs) > SETTLED_MS) no("It never reached the paper account, so nothing was changed. Send it again if you still want it.") else throw unsure
        note(r.copy(answer = answer))
        return answer
    }

    /** The trade or waiting order that carries this order's own mark. */
    private fun tagged(r: Receipt, l: PaperLook): BrokerResult? {
        val tag = Tag.of(r.id)
        return l.account.positions.firstOrNull { it.comment.endsWith(tag) }?.let { BrokerResult(ok = true, position = it.id, price = it.entryPrice) }
            ?: l.account.orders.firstOrNull { it.comment.endsWith(tag) }?.let { BrokerResult(ok = true, order = ORDERS + it.id, price = it.price) }
    }

    private fun found(r: Receipt, l: PaperLook): BrokerResult? {
        val c = json.parseToJsonElement(r.command) as JsonObject; val a = l.account; val ticket = c.long("ticket")
        fun done(position: Long? = null, order: Long? = null, price: Double? = null) = BrokerResult(ok = true, position = position, order = order, price = price)
        fun same(x: Double, y: Double) = abs(x - y) < 1e-6
        return when (c.text("type")) {
            "market", "pending" -> tagged(r, l)
                // Opened and closed again already: closed trades carry no comment, so by everything else about it.
                ?: a.recentTrades.firstOrNull { it.openedMs >= r.sentMs - 5_000 && it.symbol == c.text("symbol") && it.side.equals(if (c.buys()) "buy" else "sell", true) && same(it.volume, c.num("volume")) }?.let { done(price = it.entryPrice) }
            "close_position" -> a.positions.firstOrNull { it.id == ticket }.let { p ->
                val part = c.num("volume")
                if (p == null || part > 0 && p.volume <= r.volumeBefore - part + 1e-6) done(position = ticket) else null
            }
            "cancel_order" -> if (a.orders.none { ORDERS + it.id == ticket }) done(order = ticket) else null
            "modify_position" -> a.positions.firstOrNull { it.id == ticket }?.takeIf { same(it.sl, c.num("sl")) && same(it.tp, c.num("tp")) }?.let { done(position = ticket) }
            "modify_order" -> a.orders.firstOrNull { ORDERS + it.id == ticket }?.takeIf { same(it.price, c.num("price")) && same(it.sl, c.num("sl")) && same(it.tp, c.num("tp")) }?.let { done(order = ticket) }
            else -> null
        }
    }

    /** Checks [c] against the account and the trader's rules; answers the one step that then does it. */
    private suspend fun ready(c: JsonObject, l: PaperLook): suspend (String) -> BrokerResult {
        val a = l.account; val ticket = c.long("ticket"); val sl = c.num("sl"); val tp = c.num("tp")
        fun position() = a.positions.firstOrNull { it.id == ticket } ?: throw PaperRefused("This trade is no longer open.")
        fun order() = a.orders.firstOrNull { ORDERS + it.id == ticket } ?: throw PaperRefused("This order is no longer waiting.")
        suspend fun check(symbol: String, buy: Boolean, volume: Double, entry: Double) {
            rules.entry(RuleOrder(symbol, buy, volume, entry, sl, tp), l, deals(l), specs[symbol])?.let { throw PaperRefused(it) }
        }
        return when (val type = c.text("type")) {
            "market", "pending" -> {
                val wanted = c.text("symbol"); val buy = c.buys(); val volume = c.num("volume")
                val symbol = PaperSymbols.match(wanted, a.markets.map { it.symbol }) ?: throw PaperRefused("Paper accounts have no live price for $wanted right now, so it can't be traded here.")
                if (!(volume >= 0.01)) throw PaperRefused("The smallest size is 0.01 lots.")
                val price = if (type == "pending") c.num("price") else null
                val kind = c.text("kind")
                if (type == "pending") {
                    if (kind !in setOf("buy_limit", "buy_stop", "sell_limit", "sell_stop")) throw PaperRefused("A paper account can't hold a ${kind.replace('_', ' ')} order. Use a limit or a stop.")
                    if (c.long("expiry") > 0) throw PaperRefused("Orders on a paper account wait until you cancel them, so an end time can't be set.")
                    if (!(price!! > 0)) throw PaperRefused("The order needs a price.")
                }
                val q = PaperLogic.liveQuote(symbol, l.quotes, l.quotesMs) ?: throw PaperRefused("$symbol has no live price right now.")
                val now = if (buy) q.ask else q.bid
                // The market may have crossed the line since it was drawn: a limit must not turn into a stop.
                if (price != null) PaperLogic.waitingKind(buy, price, now).let { if (it != kind) throw PaperRefused("The price has moved past ${PaperLogic.px(price)}, so this would be a ${it.replace('_', ' ')} now. Nothing was sent.") }
                check(symbol, buy, volume, price ?: now);
                { id -> book.place(symbol, buy, volume, sl, tp, price, (c.text("comment").take(100) + " " + Tag.of(id)).trim(), id).let { m -> BrokerResult(ok = true, position = m.id.takeIf { !m.waits }, order = (ORDERS + m.id).takeIf { m.waits }, price = m.price) } }
            }
            "modify_position" -> { position(); rules.stopChange(ticket, sl, l)?.let { throw PaperRefused(it) }; { _ -> book.editTrade(ticket, sl, tp); BrokerResult(ok = true, position = ticket) } }
            "modify_order" -> {
                val o = order(); val price = c.num("price")
                // Moved, it still answers to every rule about the order itself, counted without the one it was.
                val without = l.copy(account = a.copy(orders = a.orders - o))
                rules.moved(RuleOrder(o.symbol, o.buy, o.volume, price, sl, tp), without, deals(l), specs[o.symbol])?.let { throw PaperRefused(it) };
                { _ -> book.editOrder(o.id, price, sl, tp); BrokerResult(ok = true, order = ticket) }
            }
            "close_position" -> {
                val p = position(); val part = c.num("volume")
                if (part < 0 || part > p.volume + 1e-9) throw PaperRefused("That is more than this trade has open.")
                val all = part == 0.0 || part >= p.volume - 1e-9
                if (!all && p.volume - part < 0.01 - 1e-9) throw PaperRefused("That leaves less than 0.01 lots open. Close all of it instead.")
                // The account closes by share of the trade; rounded up a hair so 0.03 never becomes 0.02.
                val pct = if (all) 100.0 else round(part / p.volume * 1e8) / 1e6
                if (!all && pct >= 99.5) throw PaperRefused("That is nearly all of it. Close all of it instead.");
                { _ -> book.close(ticket, pct, "Closed by you"); BrokerResult(ok = true, position = ticket) }
            }
            "cancel_order" -> { val o = order(); { _ -> book.cancelOrder(o.id); BrokerResult(ok = true, order = ticket) } }
            else -> throw PaperRefused("That isn't available on a paper account.")
        }
    }

    /**
     * Closes a trade and opens the same size the other way, each step known before the next. No stop or target
     * is put on the new one: only the trader's own rules ask for one, and then nothing is closed either.
     */
    private suspend fun reverse(ticket: Long): String = withContext(NonCancellable) { one.withLock {
        fun answer(why: String?, r: BrokerResult? = null) = buildJsonObject {
            put("ok", why == null); if (why != null) { put("error", "not_reversed"); put("detail", why) }; r?.position?.let { put("position", it) }
        }.toString()
        val l = try { look() } catch (e: PaperRefused) { return@withLock answer(e.message.orEmpty()) } catch (_: Exception) { return@withLock answer("The paper account did not answer, so nothing was changed. Try again.") }
        val a = l.account
        val p = a.positions.firstOrNull { it.id == ticket } ?: return@withLock answer("This trade is no longer open.")
        val buy = !p.side.equals("buy", true)
        val q = PaperLogic.liveQuote(p.symbol, l.quotes, l.quotesMs) ?: return@withLock answer("${p.symbol} has no live price right now, so nothing was changed.")
        val without = l.copy(account = a.copy(positions = a.positions - p))
        val stands = try { rules.status(RuleOrder(p.symbol, buy, p.volume, if (buy) q.ask else q.bid, 0.0, 0.0), without, deals(l), specs[p.symbol]) }
            catch (_: Exception) { return@withLock answer("Your rules could not be checked, so nothing was changed. Try again.") }
        stands.firstOrNull { it.blocking }?.let { return@withLock answer("Nothing was changed, because your rules would refuse the other way: ${it.text}. ${it.status}") }
        val open = "nothing was opened. Look under Trades before you try again."
        try { book.close(p.id, 100.0, "Closed by you") } catch (e: PaperRefused) { return@withLock answer("Nothing was changed. ${e.message}") }
            // Gone from the account it may have met its stop instead, so only the close's own answer counts.
            catch (_: Exception) { return@withLock answer("The close has not been confirmed, so $open") }
        val after = try { look() } catch (_: Exception) { return@withLock answer("The trade was closed, but the account did not answer after that, so $open") }
        if (after.account.positions.any { it.id == p.id }) return@withLock answer("The trade still shows as open, so $open")
        val order = buildJsonObject { put("type", "market"); put("symbol", p.symbol); put("side", if (buy) "buy" else "sell"); put("volume", p.volume); put("sl", 0.0); put("tp", 0.0); put("comment", "") }
        val made = try { send("flip-" + java.util.UUID.randomUUID(), order) } catch (e: CoreError) { return@withLock answer("The trade was closed. The other way has not been confirmed yet, so look under Trades before you try again.") }
        if (made.ok) answer(null, made) else answer("The trade was closed. The other way was not opened: ${made.error}")
    } }

    /** A change from the Trades list, as the plain command it comes down to. The account and the trade must be as the trader saw them. */
    private suspend fun action(o: JsonObject): JsonObject {
        val who = o["account"] as? JsonObject; val seen = o["expected"] as? JsonObject; val op = o["operation"] as? JsonObject
        fun refuse(why: String): Nothing = throw CoreError(422, "review_required", why)
        if (who == null || seen == null || op == null) refuse("The change could not be read.")
        if (who.long("login") != login || who.text("server") != server) throw CoreError(409, AccountInUse.REFUSED, "This was for another account. Nothing was sent.")
        val ticket = o.long("ticket"); val waiting = ticket >= ORDERS
        val command = when (val act = op.text("action")) {
            "edit" -> buildJsonObject { put("type", if (waiting) "modify_order" else "modify_position"); put("ticket", ticket); if (waiting) put("price", op.num("entry").takeIf { it > 0 } ?: seen.num("entry")); put("sl", op.num("sl")); put("tp", op.num("tp")) }
            "breakeven" -> buildJsonObject { put("type", "modify_position"); put("ticket", ticket); put("sl", op.num("price")); put("tp", seen.num("tp")) }
            "partial" -> buildJsonObject { put("type", "close_position"); put("ticket", ticket); put("volume", op.num("volume")) }
            "close" -> buildJsonObject { put("type", "close_position"); put("ticket", ticket) }
            "cancel" -> buildJsonObject { put("type", "cancel_order"); put("ticket", ticket) }
            else -> refuse(if (act == "breakeven_default") "Breakeven on its own isn't available on a paper account. Move the stop yourself." else "That isn't available on a paper account.")
        }
        // Asked again about one already sent: its outcome counts, not how the trade looks since.
        if (receipts().any { it.id == o.text("mutation_id") }) return command
        val a = reading { look() }.account
        fun differs(symbol: String, direction: String, volume: Double, entry: Double, sl: Double, tp: Double) = symbol != seen.text("symbol") || !direction.equals(seen.text("direction"), true) ||
            listOf(volume to "volume", entry to "entry", sl to "sl", tp to "tp").any { (v, k) -> abs(v - seen.num(k)) > 1e-6 }
        val changed = if (waiting) a.orders.firstOrNull { ORDERS + it.id == ticket }?.let { differs(it.symbol, it.kind, it.volume, it.price, it.sl, it.tp) }
            else a.positions.firstOrNull { it.id == ticket }?.let { differs(it.symbol, it.side, it.volume, it.entryPrice, it.sl, it.tp) }
        if (changed != false) refuse("This trade changed since you looked, or is no longer open. Look again and repeat it.")
        return command
    }

    /** Cancels or closes everything on this account, and says what would not go. */
    private suspend fun batch(o: JsonObject): String {
        val only = o.text("symbol"); val all = o.text("kind") == "emergency_flatten_and_disarm"
        if (!all && o.text("kind") != "cancel_all_pending") throw CoreError(404, "not_on_paper", "That isn't available on a paper account.")
        return withContext(NonCancellable) { one.withLock {
            val a = reading { look() }.account; var cancelled = 0; var closed = 0; val left = mutableListOf<String>()
            for (w in a.orders.filter { only.isEmpty() || it.symbol == only }) try { book.cancelOrder(w.id); cancelled++ } catch (_: Exception) { left += "${w.symbol} order at ${PaperLogic.px(w.price)}" }
            if (all) for (p in a.positions) try { book.close(p.id, 100.0, "Closed by you"); closed++ } catch (_: Exception) { left += "${p.symbol} ${p.side}" }
            if (left.isNotEmpty()) throw CoreError(502, "partly_done", "Closed $closed and cancelled $cancelled on $name. Still there: ${left.joinToString()}. Look under Trades.")
            buildJsonObject { put("ok", true); put("closed", closed); put("cancelled", cancelled) }.toString()
        } }
    }

    companion object {
        /** Waiting orders and trades are numbered apart on a paper account and could share a number; here they never do. */
        const val ORDERS = 4_000_000_000_000_000L
        private const val CLOSED = 5_000_000_000_000_000L
        private const val EXITS = 6_000_000_000_000_000L
        private const val CHART_FOR_MS = 30 * 60_000L
        /** After this an order that is not on the account did not arrive: the hub answers or gives up well inside it. */
        const val SETTLED_MS = 90_000L

        /** An order is sent again only this soon after the first time: later, it may no longer be wanted. */
        const val AGAIN_MS = 30_000L

        private fun JsonObject.text(k: String): String = (this[k] as? JsonPrimitive)?.contentOrNull.orEmpty()
        private fun JsonObject.num(k: String): Double = (this[k] as? JsonPrimitive)?.doubleOrNull?.takeIf { it.isFinite() } ?: 0.0
        private fun JsonObject.long(k: String): Long = (this[k] as? JsonPrimitive)?.longOrNull ?: 0L
        private fun JsonObject.buys(): Boolean = if (text("type") == "pending") text("kind").startsWith("buy") else text("side") == "buy"
    }
}

/** An order's own mark at the end of its comment, so it can be found again. Never shown. */
internal object Tag {
    fun of(id: String): String = "~" + java.security.MessageDigest.getInstance("SHA-256").digest(id.toByteArray()).take(6).joinToString("") { "%02x".format(it) }
    fun off(comment: String): String = comment.replace(Regex("""\s*~[0-9a-f]{12}$"""), "")
}

internal object PaperSymbols {
    /** The name [of] uses for the market [symbol] is, whatever a broker adds to it; null when it has none. */
    fun match(symbol: String, of: Collection<String>): String? {
        if (symbol in of) return symbol
        fun plain(s: String): String = PriceAlertWords.canonical(s).let { c -> when { c.startsWith("GOLD") -> "XAUUSD"; c.startsWith("SPX500") -> "SP500"; c.startsWith("DE40") -> "GER40"; else -> c } }
        val want = plain(symbol)
        return of.filter { plain(it) == want || suffixed(it, symbol) || suffixed(symbol, it) }.minWithOrNull(compareBy({ it.length }, { it }))
    }
    private fun suffixed(long: String, short: String): Boolean = short.length >= 3 && long.length > short.length && long.startsWith(short, true) && long.substring(short.length).let { it[0] in "._-+#" || it == "m" }
}
