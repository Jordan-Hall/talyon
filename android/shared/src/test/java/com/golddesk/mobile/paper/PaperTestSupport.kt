package com.golddesk.mobile.paper

import android.content.SharedPreferences
import com.golddesk.mobile.data.CalendarView
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.ui.AnonymousPaperStore
import com.golddesk.mobile.ui.PaperSymbolUi
import kotlinx.coroutines.CompletableDeferred
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/** The phone's settings store, in memory. */
internal class MemoryPrefs : SharedPreferences {
    val held = HashMap<String, Any?>()
    override fun getAll(): MutableMap<String, *> = held
    override fun getString(k: String?, d: String?) = held[k] as String? ?: d
    override fun getStringSet(k: String?, d: MutableSet<String>?) = d
    override fun getInt(k: String?, d: Int) = d
    override fun getLong(k: String?, d: Long) = d
    override fun getFloat(k: String?, d: Float) = d
    override fun getBoolean(k: String?, d: Boolean) = held[k] as? Boolean ?: d
    override fun contains(k: String?) = k in held
    override fun registerOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    override fun unregisterOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        override fun putString(k: String, v: String?) = also { held[k] = v }
        override fun putStringSet(k: String, v: MutableSet<String>?) = this
        override fun putInt(k: String, v: Int) = this
        override fun putLong(k: String, v: Long) = this
        override fun putFloat(k: String, v: Float) = this
        override fun putBoolean(k: String, v: Boolean) = also { held[k] = v }
        override fun remove(k: String) = also { held.remove(k) }
        override fun clear() = also { held.clear() }
        override fun commit() = true
        override fun apply() {}
    }
}

internal class MemoryKeep : Keep {
    val held = HashMap<String, String>()
    override fun get(key: String) = held[key]
    override fun put(key: String, value: String?) { if (value == null) held.remove(key) else held[key] = value }
}

internal fun gold(bid: Double = 4000.0, note: String = "", ask: Double = bid + 0.2) = PaperSymbolUi("XAUUSD", bid, ask, 100.0, System.currentTimeMillis(), note)

/** The phone's own paper account, with the ways an answer can go wrong. */
internal class TestBook(val store: AnonymousPaperStore = AnonymousPaperStore(MemoryPrefs()), id: Long = 1, val clock: () -> Long = System::currentTimeMillis) : PaperBook {
    var quotes: List<PaperSymbolUi> = listOf(gold())
    private val real = PhonePaperBook(store, id, clock) { quotes }
    /** Changes that reached the account. */
    val done = mutableListOf<String>()
    /** Runs after a change was made and before its answer is given. */
    var after: suspend () -> Unit = {}
    /** Runs before a change is made. */
    var before: suspend () -> Unit = {}
    var beforeRead: () -> Unit = {}
    /** Rules said to be the account's instead of the ones it keeps. */
    var own: (() -> List<JsonObject>)? = null
    /** As the hub is since it knows an order by its number: says how far its trades go back, and places nothing twice. */
    var numbered = false
    private val placed = HashMap<String, PaperMade>()
    /** Each order's number, as often as it was sent. */
    val sent = mutableListOf<String>()

    override val key = real.key
    override val tradesKept get() = real.tradesKept
    override suspend fun read(): PaperLook { beforeRead(); return real.read().let { if (numbered) it.copy(account = it.account.copy(tradesSinceMs = 0)) else it } }
    private suspend fun <T> change(what: String, work: suspend () -> T): T { before(); return work().also { done += what; after() } }
    override suspend fun place(symbol: String, buy: Boolean, volume: Double, sl: Double, tp: Double, price: Double?, comment: String, request: String): PaperMade {
        sent += request
        placed[request]?.takeIf { numbered }?.let { before(); after(); return it }
        return change("place") { real.place(symbol, buy, volume, sl, tp, price, comment, request).also { placed[request] = it } }
    }
    override suspend fun editOrder(id: Long, price: Double, sl: Double, tp: Double) = change("editOrder") { real.editOrder(id, price, sl, tp) }
    override suspend fun cancelOrder(id: Long) = change("cancelOrder") { real.cancelOrder(id) }
    override suspend fun editTrade(id: Long, sl: Double, tp: Double) = change("editTrade") { real.editTrade(id, sl, tp) }
    override suspend fun close(id: Long, pct: Double, reason: String) = change("close") { real.close(id, pct, reason) }
    override suspend fun rulebook(now: Long) = own?.let { com.golddesk.mobile.hub.RuleBookSide(it(), emptyList()) } ?: real.rulebook(now)
    override suspend fun changeRules(op: com.golddesk.mobile.hub.RuleOp, now: Long) = change("rules") { real.changeRules(op, now) }
    fun account() = store.list(quotes).first { "paper-phone:${it.id}" == key }
}

internal class TestSources : RuleSources {
    var mt5: () -> List<JsonObject>? = { null }
    var news: () -> CalendarView? = { null }
    var closes: List<Double> = emptyList()
    override suspend fun mt5Rules() = mt5()
    override suspend fun calendar() = news()
    override suspend fun bars(symbol: String, tf: String, count: Int) = closes.mapIndexed { i, c -> CoreBar(i.toLong(), c, c, c, c, 0.0) }
}

internal class TestMarket(private val engine: CoreClient? = null, private val names: List<String> = emptyList()) : PaperMarketData {
    override suspend fun bars(symbol: String, tf: String, count: Int, before: Long?): List<CoreBar> = emptyList()
    override fun engine() = engine
    override fun engineSymbols(): Collection<String> = names
}

internal class Bench(engine: CoreClient? = null, names: List<String> = emptyList(), store: AnonymousPaperStore = AnonymousPaperStore(MemoryPrefs()), id: Long = 1) {
    var later = 0L
    val clock = { System.currentTimeMillis() + later }
    val keep = MemoryKeep()
    val book = TestBook(store, id)
    val sources = TestSources()
    val rules = PaperRules(book, sources, keep, clock)
    val desk = desk()
    val client = CoreClient("http://127.0.0.1:1", desk = desk)
    private val market = TestMarket(engine, names)
    /** The same account opened again, as after the app was closed. */
    fun desk() = PaperDesk(book, "Practice", rules, object : PaperMarketData {
        override suspend fun bars(symbol: String, tf: String, count: Int, before: Long?) = market.bars(symbol, tf, count, before)
        override fun engine() = market.engine()
        override fun engineSymbols() = market.engineSymbols()
    }, keep, clock, pause = { }, wait = { waits(it) })
    var waits: suspend (Long) -> Unit = { }
}

internal fun rule(metric: String, op: String, value: Number, event: String = "entry", action: String = "\"refuse\"", then: String = "", id: String = metric, extra: String = ""): JsonObject = Json.parseToJsonElement(
    """{"id":"$id","note":"","when":{"event":"$event","who":"all","symbols":[],"days":[],"hours":null},"limit":{"metric":"$metric","op":"$op","value":$value,"window":"day"},"action":$action${if (then.isEmpty()) "" else ",\"then\":$then"}$extra}""",
).jsonObject

internal val NEEDS_STOP = rule("has_stop", "is", 0)

internal fun market(side: String = "buy", volume: Double = 0.1, sl: Double = 0.0, tp: Double = 0.0, symbol: String = "XAUUSD"): JsonObject = buildJsonObject {
    put("type", "market"); put("symbol", symbol); put("side", side); put("volume", volume); put("sl", sl); put("tp", tp)
}
internal fun pending(kind: String, price: Double, volume: Double = 0.1, sl: Double = 0.0, tp: Double = 0.0): JsonObject = buildJsonObject {
    put("type", "pending"); put("symbol", "XAUUSD"); put("kind", kind); put("volume", volume); put("price", price); put("sl", sl); put("tp", tp)
}
internal fun change(type: String, ticket: Long, more: Map<String, Double> = emptyMap()): JsonObject = buildJsonObject { put("type", type); put("ticket", ticket); more.forEach { (k, v) -> put(k, v) } }

internal class Gate { val reached = CompletableDeferred<Unit>(); val open = CompletableDeferred<Unit>(); suspend fun pass() { reached.complete(Unit); open.await() } }
