package com.golddesk.mobile.paper

import com.golddesk.mobile.hub.HubClient
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.RuleBookSide
import com.golddesk.mobile.hub.RuleOp
import com.golddesk.mobile.hub.RuleSync
import com.golddesk.mobile.ui.AnonymousPaperStore
import com.golddesk.mobile.ui.PaperAccountUi
import com.golddesk.mobile.ui.PaperLogic
import com.golddesk.mobile.ui.PaperSymbolUi
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** A definite no: nothing was changed. Anything else thrown by a change may have gone through. */
internal class PaperRefused(message: String) : IllegalStateException(message)

/** A paper account as it stands, the prices it is marked at, and when those were read. */
internal data class PaperLook(val account: PaperAccountUi, val quotes: List<PaperSymbolUi>, val quotesMs: Long)

/** What a new order became. */
internal data class PaperMade(val id: Long, val waits: Boolean, val price: Double?)

/** Where one paper account is kept: on the hub, or on this phone. */
internal interface PaperBook {
    val key: String
    suspend fun read(): PaperLook
    /** At the price now, or with [price] an order that waits for it. [request] is the order's own number: sent again under it, it is not placed again. */
    suspend fun place(symbol: String, buy: Boolean, volume: Double, sl: Double, tp: Double, price: Double?, comment: String, request: String): PaperMade
    suspend fun editOrder(id: Long, price: Double, sl: Double, tp: Double)
    suspend fun cancelOrder(id: Long)
    suspend fun editTrade(id: Long, sl: Double, tp: Double)
    suspend fun close(id: Long, pct: Double, reason: String)
    /** The rules kept with this account itself and the changes waiting on them, with every wait that is over applied. */
    suspend fun rulebook(now: Long): RuleBookSide
    /** Makes one change to them, by the engine's own waiting rules. Answers the book as it then stands. */
    suspend fun changeRules(op: RuleOp, now: Long): RuleBookSide
    /** The most closed trades it ever answers with: a list this long may not go back far enough. */
    val tradesKept: Int
}

private const val RULES_UNREAD = "This paper account's own rules could not be read."

/** A book as it is kept: the rules, and what waits. Unreadable is an error, never "no rules". */
private fun bookOf(rules: JsonElement?, pending: JsonElement?, now: Long): RuleBookSide {
    val list = rules?.takeIf { it !is JsonNull }?.let { RuleSync.rules(it, "on this paper account") }.orEmpty()
    val waiting = RuleSync.changes(pending) ?: throw RuleSync.Unreadable("The changes waiting on this paper account's rules could not be read.")
    return RuleSync.settled(RuleBookSide(list, waiting), now)
}

private const val GONE = "This paper account is no longer there. Choose another under Accounts."

internal class HubPaperBook(private val client: HubClient, private val id: Long, private val clock: () -> Long = System::currentTimeMillis) : PaperBook {
    override val key = "paper-hub:$id"
    override val tradesKept = 40

    override suspend fun read(): PaperLook {
        val (accounts, quotes) = PaperLogic.parseList(client.paperAccountsJson())
        val a = accounts.firstOrNull { it.id == id } ?: throw PaperRefused(GONE)
        // The hub lists only the prices it would fill at this moment, so they are as fresh as its answer.
        return PaperLook(a, quotes, clock())
    }

    /** The hub's 4xx is a no before anything was done; a lost answer is not. Nor is a 401: signing out as the answer arrives gives one too. */
    private suspend fun <T> change(work: suspend () -> T): T = try { work() } catch (e: HubError) {
        if (e.code in 400..499 && e.code != 408 && e.code != 401) throw PaperRefused(e.error) else throw e
    }

    override suspend fun place(symbol: String, buy: Boolean, volume: Double, sl: Double, tp: Double, price: Double?, comment: String, request: String): PaperMade = change {
        val raw = client.placePaperOrder(id, buildJsonObject {
            put("symbol", symbol); put("side", if (buy) "buy" else "sell"); put("volume", volume); put("risk_pct", 0.0)
            put("sl", sl); put("tp", tp); if (price != null) put("price", price); put("comment", comment)
            put("client_mutation_id", number(request))
        })
        val r = (Json.parseToJsonElement(raw) as? JsonObject)?.get("result") as? JsonObject
        fun num(k: String) = (r?.get(k) as? JsonPrimitive)
        val waiting = num("order_id")?.longOrNull
        PaperMade(waiting ?: num("position_id")?.longOrNull ?: error("The hub did not say what the order became."), waiting != null,
            listOf("entry_price", "price").firstNotNullOfOrNull { num(it)?.contentOrNull?.toDoubleOrNull() })
    }

    override suspend fun editOrder(id: Long, price: Double, sl: Double, tp: Double) { change { client.modifyPaperOrder(this.id, id, buildJsonObject { put("price", price); put("sl", sl); put("tp", tp) }) } }
    override suspend fun cancelOrder(id: Long) { change { client.cancelPaperOrder(this.id, id) } }
    override suspend fun editTrade(id: Long, sl: Double, tp: Double) { change { client.modifyPaperPosition(this.id, id, buildJsonObject { put("sl", sl); put("tp", tp) }) } }
    override suspend fun close(id: Long, pct: Double, reason: String) { change { client.closePaperPosition(this.id, id, buildJsonObject { put("close_pct", pct); put("reason", reason) }) } }

    /** [settings] go back as they came, apart from what waits. */
    private class Saved(val version: Long?, val settings: JsonObject?, val book: RuleBookSide)

    private suspend fun config(now: Long): Saved {
        fun unread(): Nothing = throw RuleSync.Unreadable(RULES_UNREAD)
        val answer = Json.parseToJsonElement(client.paperConfigJson(id)) as? JsonObject ?: unread()
        val c = when (val it = answer["config"]) { is JsonNull -> return Saved(0, answer["defaults"] as? JsonObject, RuleBookSide(emptyList(), emptyList())); is JsonObject -> it; else -> unread() }
        val settings = when (val s = c["settings"]) { null, JsonNull -> null; is JsonObject -> s; else -> unread() }
        return Saved((c["version"] as? JsonPrimitive)?.longOrNull, settings, bookOf(c["rulebook"], settings?.get(RuleSync.PENDING_KEY), now))
    }

    override suspend fun rulebook(now: Long): RuleBookSide = config(now).book

    override suspend fun changeRules(op: RuleOp, now: Long): RuleBookSide {
        val unsure = "The paper account has not confirmed this yet. Look at your rules again before you repeat it."
        // Another device can save between the read and the write: then what it saved is read, and this change made to that.
        repeat(3) { attempt ->
            val have = change { config(now) }
            if (attempt > 0 && RuleBookEdit.done(have.book, op)) return have.book
            val next = RuleBookEdit.apply(have.book, op, now)
            val version = have.version ?: throw RuleSync.Unreadable(RULES_UNREAD)
            try {
                client.putPaperConfigJson(id, buildJsonObject {
                    put("base_version", version)
                    put("settings", JsonObject(have.settings.orEmpty() + (RuleSync.PENDING_KEY to JsonArray(next.pending))))
                    put("rulebook", JsonArray(next.rules))
                })
                return next
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                if (e is HubError && e.code == 409) return@repeat
                if (e is HubError && e.code in 400..499 && e.code != 408 && e.code != 401) throw PaperRefused(e.error)
                // The answer was lost: what is saved now says whether it was a yes. It is never written twice.
                val now2 = try { config(now).book } catch (c: CancellationException) { throw c } catch (_: Exception) { throw IllegalStateException(unsure) }
                if (RuleBookEdit.done(now2, op)) return now2
                throw IllegalStateException(unsure)
            }
        }
        throw PaperRefused("Other devices kept changing this account's rules, so nothing was saved. Try again.")
    }

    private companion object {
        private val NUMBER = Regex("[A-Za-z0-9\\-_.:]{8,80}")
        /** The order's own number, or one that always comes out the same for it when the hub can't take it as it is. */
        fun number(request: String): String = if (NUMBER.matches(request)) request
            else "p-" + java.security.MessageDigest.getInstance("SHA-256").digest(request.toByteArray()).take(16).joinToString("") { "%02x".format(it) }
    }
}

/** Kept on this phone, filled at the public prices, its own rules with it. */
internal class PhonePaperBook(
    private val store: AnonymousPaperStore,
    private val id: Long,
    private val clock: () -> Long = System::currentTimeMillis,
    private val prices: suspend () -> List<PaperSymbolUi>,
) : PaperBook {
    override val key = "paper-phone:$id"
    override val tradesKept = AnonymousPaperStore.TRADES_KEPT
    private var last: List<PaperSymbolUi> = emptyList()
    private var lastMs = 0L

    private suspend fun quotes(): List<PaperSymbolUi> {
        // Prices that did not come leave the last ones, which go stale on their own and then fill nothing.
        try { last = prices(); lastMs = clock() } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        return last
    }

    override suspend fun read(): PaperLook {
        val q = quotes()
        return PaperLook(store.list(q).firstOrNull { it.id == id } ?: throw PaperRefused(GONE), q, lastMs)
    }

    /** The store works in one step under its lock: when it throws, nothing changed. */
    private suspend fun <T> change(work: (List<PaperSymbolUi>) -> T): T {
        val q = quotes()
        if (clock() - lastMs > FRESH_MS) throw PaperRefused("There are no live prices right now. Check your connection and try again.")
        return try { work(q) } catch (e: IllegalArgumentException) { throw PaperRefused(e.message.orEmpty()) } catch (e: IllegalStateException) { throw PaperRefused(e.message.orEmpty()) }
    }

    override suspend fun place(symbol: String, buy: Boolean, volume: Double, sl: Double, tp: Double, price: Double?, comment: String, request: String): PaperMade =
        change { q -> store.place(id, symbol, if (buy) "buy" else "sell", 0.0, sl, tp, q, volume, price, comment).second.let { PaperMade(it.id, it.waits, it.price) } }
    override suspend fun editOrder(id: Long, price: Double, sl: Double, tp: Double) { change { q -> store.modifyOrder(this.id, id, price, sl, tp, q) } }
    override suspend fun cancelOrder(id: Long) { change { q -> store.cancelOrder(this.id, id, q) } }
    override suspend fun editTrade(id: Long, sl: Double, tp: Double) { change { q -> store.modifyPosition(this.id, id, sl, tp, q) } }
    override suspend fun close(id: Long, pct: Double, reason: String) { change { q -> store.closePosition(this.id, id, pct, reason, q) } }

    private fun read(raw: String?, now: Long): RuleBookSide {
        if (raw == null) return RuleBookSide(emptyList(), emptyList())
        val o = runCatching { Json.parseToJsonElement(raw) as? JsonObject }.getOrNull() ?: throw RuleSync.Unreadable(RULES_UNREAD)
        return bookOf(o["rules"] ?: throw RuleSync.Unreadable(RULES_UNREAD), o["pending"], now)
    }
    override suspend fun rulebook(now: Long): RuleBookSide = read(store.rules(id), now)
    override suspend fun changeRules(op: RuleOp, now: Long): RuleBookSide = read(store.editRules(id) { raw ->
        val next = RuleBookEdit.apply(read(raw, now), op, now)
        JsonObject(mapOf("rules" to JsonArray(next.rules), "pending" to JsonArray(next.pending))).toString()
    }, now)

    private companion object { const val FRESH_MS = 60_000L }
}
