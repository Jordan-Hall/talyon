package com.golddesk.mobile.orderflow.sources

import com.golddesk.mobile.orderflow.OrderFlowAlign
import com.golddesk.mobile.hub.HubJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.TreeMap

/**
 * dxFeed's dxLink WebSocket protocol, as published in its AsyncAPI document
 * (github.com/dxFeed/dxLink, dxlink-specification/asyncapi.yml, version
 * 1.0.2). Pure: no sockets, so every message shape is tested.
 *
 * Flow: SETUP (both ways) → AUTH → AUTH_STATE AUTHORIZED → CHANNEL_REQUEST
 * (FEED) → CHANNEL_OPENED → FEED_SETUP (COMPACT, our fields) → FEED_CONFIG →
 * FEED_SUBSCRIPTION → FEED_DATA... with KEEPALIVE inside the server's timeout.
 */
object DxLink {
    const val MAIN = 0
    const val FEED_CHANNEL = 1
    const val VERSION = "0.1-talyon/1.0"
    const val KEEPALIVE_S = 60

    // Event flag bits (dxFeed EventFlags).
    const val TX_PENDING = 0x01
    const val REMOVE_EVENT = 0x02
    const val SNAPSHOT_BEGIN = 0x04
    const val SNAPSHOT_END = 0x08
    const val SNAPSHOT_SNIP = 0x10

    val QUOTE_FIELDS = listOf("eventType", "eventSymbol", "bidPrice", "askPrice", "bidSize", "askSize")
    val TNS_FIELDS = listOf(
        "eventType", "eventSymbol", "eventFlags", "time", "price", "size", "bidPrice", "askPrice",
        "aggressorSide", "validTick", "spreadLeg", "type",
    )
    val ORDER_FIELDS = listOf("eventType", "eventSymbol", "eventFlags", "index", "time", "source", "orderSide", "price", "size")
    val FIELDS: Map<String, List<String>> = mapOf("Quote" to QUOTE_FIELDS, "TimeAndSale" to TNS_FIELDS, "Order" to ORDER_FIELDS)

    fun setup(): String = buildJsonObject {
        put("type", "SETUP"); put("channel", MAIN)
        put("keepaliveTimeout", KEEPALIVE_S); put("acceptKeepaliveTimeout", KEEPALIVE_S); put("version", VERSION)
    }.toString()

    fun auth(token: String): String = buildJsonObject { put("type", "AUTH"); put("channel", MAIN); put("token", token) }.toString()

    fun keepalive(): String = """{"type":"KEEPALIVE","channel":0}"""

    fun channelRequest(channel: Int = FEED_CHANNEL): String = buildJsonObject {
        put("type", "CHANNEL_REQUEST"); put("channel", channel); put("service", "FEED")
        put("parameters", buildJsonObject { put("contract", "AUTO") })
    }.toString()

    fun feedSetup(channel: Int = FEED_CHANNEL): String = buildJsonObject {
        put("type", "FEED_SETUP"); put("channel", channel)
        put("acceptAggregationPeriod", 0)
        put("acceptDataFormat", "COMPACT")
        put("acceptEventFields", buildJsonObject {
            for ((type, fields) in FIELDS) put(type, buildJsonArray { fields.forEach { add(JsonPrimitive(it)) } })
        })
    }.toString()

    /** Quote, TimeAndSale and the Order book from [orderSource] for [symbol]. */
    fun subscribe(symbol: String, orderSource: String, channel: Int = FEED_CHANNEL): String =
        subscription("add", channel, listOf(sub("Quote", symbol), sub("TimeAndSale", symbol), sub("Order", symbol, orderSource)))

    /** Drop and take again the Order subscription: the server sends the book afresh. */
    fun resubscribeOrders(symbol: String, orderSource: String, channel: Int = FEED_CHANNEL): List<String> = listOf(
        subscription("remove", channel, listOf(sub("Order", symbol, orderSource))),
        subscription("add", channel, listOf(sub("Order", symbol, orderSource))),
    )

    private fun sub(type: String, symbol: String, source: String? = null) = buildJsonObject {
        put("type", type); put("symbol", symbol); if (source != null) put("source", source)
    }

    private fun subscription(op: String, channel: Int, items: List<JsonObject>): String = buildJsonObject {
        put("type", "FEED_SUBSCRIPTION"); put("channel", channel); put(op, JsonArray(items))
    }.toString()
}

/** A message from the server. */
sealed interface DxIn {
    data class Setup(val keepaliveTimeoutS: Int?) : DxIn
    data class AuthState(val authorized: Boolean) : DxIn
    data class ChannelOpened(val channel: Int) : DxIn
    data class ChannelClosed(val channel: Int) : DxIn
    data class FeedConfig(val channel: Int) : DxIn
    data class FeedData(val channel: Int, val events: List<DxEvent>) : DxIn
    data class Error(val kind: String, val message: String) : DxIn
    data object Keepalive : DxIn
    data class Other(val type: String) : DxIn
}

sealed interface DxEvent {
    val symbol: String

    data class Quote(override val symbol: String, val bid: Double, val ask: Double) : DxEvent

    data class TimeAndSale(
        override val symbol: String,
        val flags: Int,
        val time: Long,
        val price: Double,
        val size: Double,
        val bid: Double,
        val ask: Double,
        val aggressor: String?,
        val validTick: Boolean?,
        val spreadLeg: Boolean?,
        val type: String?,
    ) : DxEvent

    data class Order(
        override val symbol: String,
        val flags: Int,
        val index: Long,
        val time: Long,
        val source: String?,
        val side: String?,
        val price: Double,
        val size: Double,
    ) : DxEvent
}

/**
 * Reads server messages. Keeps the field order each FEED_CONFIG announces,
 * since COMPACT data is values only, in that order.
 */
class DxLinkDecoder {
    private val fields = HashMap<String, List<String>>(DxLink.FIELDS)

    /** Events of kinds this app does not read are left out. */
    fun decode(text: String): DxIn {
        val o = runCatching { HubJson.parseToJsonElement(text) }.getOrNull() as? JsonObject ?: return DxIn.Other("unreadable")
        val type = o.str("type") ?: return DxIn.Other("untyped")
        val channel = o.num("channel")?.toInt() ?: 0
        return when (type) {
            "SETUP" -> DxIn.Setup(o.num("keepaliveTimeout")?.toInt())
            "AUTH_STATE" -> DxIn.AuthState(o.str("state") == "AUTHORIZED")
            "CHANNEL_OPENED" -> DxIn.ChannelOpened(channel)
            "CHANNEL_CLOSED" -> DxIn.ChannelClosed(channel)
            "KEEPALIVE" -> DxIn.Keepalive
            "ERROR" -> DxIn.Error(o.str("error") ?: "UNKNOWN", o.str("message").orEmpty())
            "FEED_CONFIG" -> {
                (o["eventFields"] as? JsonObject)?.forEach { (k, v) ->
                    val list = (v as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.content }
                    if (!list.isNullOrEmpty()) fields[k] = list
                }
                DxIn.FeedConfig(channel)
            }
            // The schema names the array `events`; its examples use `data`. Both are read.
            "FEED_DATA" -> DxIn.FeedData(channel, events((o["data"] ?: o["events"]) as? JsonArray ?: JsonArray(emptyList())))
            else -> DxIn.Other(type)
        }
    }

    private fun events(a: JsonArray): List<DxEvent> {
        val out = ArrayList<DxEvent>()
        if (a.isEmpty()) return out
        if (a[0] is JsonPrimitive) {
            // COMPACT: "Type", [values...], "Type", [values...]
            var i = 0
            while (i + 1 < a.size) {
                val type = (a[i] as? JsonPrimitive)?.content
                val values = a[i + 1] as? JsonArray
                i += 2
                if (type == null || values == null) continue
                val f = fields[type] ?: continue
                if (f.isEmpty()) continue
                var j = 0
                while (j + f.size <= values.size) {
                    val m = HashMap<String, JsonElement>(f.size * 2)
                    for (k in f.indices) m[f[k]] = values[j + k]
                    event(type, m)?.let(out::add)
                    j += f.size
                }
            }
        } else {
            for (e in a) {
                val o = e as? JsonObject ?: continue
                val type = o.str("eventType") ?: continue
                event(type, o)?.let(out::add)
            }
        }
        return out
    }

    private fun event(type: String, m: Map<String, JsonElement>): DxEvent? {
        val sym = m.str("eventSymbol") ?: return null
        return when (type) {
            "Quote" -> DxEvent.Quote(sym, m.dbl("bidPrice"), m.dbl("askPrice"))
            "TimeAndSale" -> DxEvent.TimeAndSale(
                sym, m.num("eventFlags")?.toInt() ?: 0, m.num("time")?.toLong() ?: 0L,
                m.dbl("price"), m.dbl("size"), m.dbl("bidPrice"), m.dbl("askPrice"),
                m.str("aggressorSide"), m.bool("validTick"), m.bool("spreadLeg"), m.str("type"),
            )
            "Order" -> DxEvent.Order(
                sym, m.num("eventFlags")?.toInt() ?: 0, m.long("index") ?: return null, m.num("time")?.toLong() ?: 0L,
                m.str("source"), m.str("orderSide"), m.dbl("price"), m.dbl("size"),
            )
            else -> null
        }
    }

    private fun Map<String, JsonElement>.str(k: String): String? =
        (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content

    /** A number, or "NaN" / "Infinity" as dxLink sends them; NaN when absent. */
    private fun Map<String, JsonElement>.dbl(k: String): Double =
        (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content?.toDoubleOrNull() ?: Double.NaN

    private fun Map<String, JsonElement>.num(k: String): Double? = dbl(k).takeIf { it.isFinite() }

    private fun Map<String, JsonElement>.long(k: String): Long? {
        val c = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content ?: return null
        return c.toLongOrNull() ?: c.toDoubleOrNull()?.takeIf { it.isFinite() }?.toLong()
    }

    private fun Map<String, JsonElement>.bool(k: String): Boolean? {
        val p = this[k] as? JsonPrimitive ?: return null
        if (p is JsonNull) return null
        return p.booleanOrNull ?: when (p.content) { "1" -> true; "0" -> false; else -> null }
    }
}

/** dxFeed values to the engine's units. */
object DxConvert {
    /** Dollars to tenths of a dollar; rounded, never truncated (2650.1 × 10 is 26500.999…). */
    fun tenths(price: Double): Long? = units(price, 1)

    /** A price in units of 10^-[decimals], rounded; null for none. */
    fun units(price: Double, decimals: Int): Long? =
        if (price.isFinite() && price > 0) Math.round(price * OrderFlowAlign.scale(decimals)) else null

    fun contracts(size: Double): Long? = if (size.isFinite() && size > 0) Math.round(size).takeIf { it > 0 } else null

    /**
     * The aggressor: true for a buyer, false for a seller, null when it
     * cannot be told. dxFeed's `aggressorSide` is BUY, SELL or UNDEFINED
     * (1, 2, 0 in its numeric form). When undefined, a print at or above the
     * offer is a buyer's and at or below the bid a seller's.
     */
    fun aggressor(side: String?, price: Double, bid: Double, ask: Double): Boolean? {
        when (side?.trim()?.uppercase()) {
            "BUY", "1" -> return true
            "SELL", "2" -> return false
        }
        if (!price.isFinite()) return null
        if (ask.isFinite() && ask > 0 && price >= ask) return true
        if (bid.isFinite() && bid > 0 && price <= bid) return false
        return null
    }

    /**
     * A TimeAndSale as an engine trade, or null for one that is not a plain
     * trade (a correction, a cancel, a spread leg, an invalid tick, a removal)
     * or whose aggressor cannot be told.
     */
    fun trade(e: DxEvent.TimeAndSale, t: Long, decimals: Int = 1): GoldMsg.Trade? {
        if (e.flags and DxLink.REMOVE_EVENT != 0) return null
        if (e.validTick == false || e.spreadLeg == true) return null
        if (e.type != null && e.type.uppercase() != "NEW") return null
        val p = units(e.price, decimals) ?: return null
        val q = contracts(e.size) ?: return null
        val buy = aggressor(e.aggressor, e.price, e.bid, e.ask) ?: return null
        return GoldMsg.Trade(t, p, q, buy, if (e.time > 0) e.time else t)
    }
}

/**
 * dxFeed Order events summed into price levels. Each order has an index;
 * an update to an index first takes its old size off its old price (orders
 * move), then adds the new. A removal flag, or a size of 0 or NaN, removes
 * the order. Events between SNAPSHOT_BEGIN and SNAPSHOT_END (or SNIP) build
 * one book, sent as one snapshot; while TX_PENDING is set, changes are held
 * and sent as one diff when the transaction ends.
 *
 * If the server never marks a snapshot, the first finished change sends the
 * whole book as a snapshot, then diffs follow.
 */
class DxOrderBook(private val decimals: Int = 1) {
    private data class Entry(val bid: Boolean, val price: Long, val size: Long)

    private val orders = HashMap<Long, Entry>()
    private val bids = TreeMap<Long, Long>()
    private val asks = TreeMap<Long, Long>()
    private val changedBids = HashSet<Long>()
    private val changedAsks = HashSet<Long>()
    private var inSnapshot = false
    private var haveSnapshot = false

    val levels: Int get() = synchronized(this) { bids.size + asks.size }

    /** Forget everything; the next book from the server starts afresh. */
    fun reset() = synchronized(this) {
        orders.clear(); bids.clear(); asks.clear(); changedBids.clear(); changedAsks.clear()
        inSnapshot = false; haveSnapshot = false
    }

    /** One Order event; returns the message to send, if this event finishes one. */
    fun apply(e: DxEvent.Order, t: Long): GoldMsg? = synchronized(this) {
        val f = e.flags
        if (f and DxLink.SNAPSHOT_BEGIN != 0) {
            orders.clear(); bids.clear(); asks.clear(); changedBids.clear(); changedAsks.clear()
            inSnapshot = true
        }
        orders.remove(e.index)?.let { old -> add(old.bid, old.price, -old.size) }
        val side = e.side?.trim()?.uppercase()
        val bid = when (side) { "BUY", "1" -> true; "SELL", "2" -> false; else -> null }
        val price = DxConvert.units(e.price, decimals)
        val size = DxConvert.contracts(e.size)
        val removal = f and DxLink.REMOVE_EVENT != 0 || price == null || size == null || bid == null
        if (!removal) {
            orders[e.index] = Entry(bid!!, price!!, size!!)
            add(bid, price, size)
        }
        if (inSnapshot) {
            if (f and (DxLink.SNAPSHOT_END or DxLink.SNAPSHOT_SNIP) == 0) return@synchronized null
            inSnapshot = false
            haveSnapshot = true
            changedBids.clear(); changedAsks.clear()
            return@synchronized snapshot(t)
        }
        if (f and DxLink.TX_PENDING != 0) return@synchronized null
        if (!haveSnapshot) {
            haveSnapshot = true
            changedBids.clear(); changedAsks.clear()
            return@synchronized snapshot(t)
        }
        if (changedBids.isEmpty() && changedAsks.isEmpty()) return@synchronized null
        val d = GoldMsg.Diff(
            t,
            changedBids.sorted().map { GoldLevel(it, bids[it] ?: 0L) },
            changedAsks.sorted().map { GoldLevel(it, asks[it] ?: 0L) },
        )
        changedBids.clear(); changedAsks.clear()
        d
    }

    private fun snapshot(t: Long) = GoldMsg.Snapshot(
        t,
        bids.descendingMap().map { (p, q) -> GoldLevel(p, q) },
        asks.map { (p, q) -> GoldLevel(p, q) },
    )

    private fun add(bid: Boolean, price: Long, delta: Long) {
        val book = if (bid) bids else asks
        val now = (book[price] ?: 0L) + delta
        if (now > 0) book[price] = now else book.remove(price)
        (if (bid) changedBids else changedAsks).add(price)
    }
}
