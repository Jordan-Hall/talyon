package com.golddesk.mobile.orderflow

import com.golddesk.mobile.hub.HubJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/**
 * Order-flow frames, version 1 (docs/ORDERFLOW.md, Frames). Prices are
 * integers in the instrument's price unit (divide by 10^pd); sizes are lots.
 *
 * The reader is strict: a field of the wrong type (a number sent as a
 * string, an array where a number belongs) drops the whole frame, and a kind
 * or version this app does not know is ignored rather than guessed at.
 */
sealed interface OfFrame {
    val sym: String
}

data class OfVenue(val id: Int, val label: String)

data class OfMeta(
    override val sym: String,
    /** Plain words for what the data is, shown as it is ("Exchange data"). */
    val source: String,
    val pd: Int,
    val qd: Int,
    val lot: Long,
    val heatMs: Long,
    val barMs: Long,
    val venues: List<OfVenue>,
) : OfFrame

/** One heat column: resting lots per cell, upwards from [p0]. */
class OfHeat(
    override val sym: String,
    val t: Long,
    val d: Long,
    val tick: Long,
    val p0: Long,
    val q: IntArray,
    val bb: Long,
    val ba: Long,
    val bd: Long,
    val ad: Long,
    val lo: Long,
    val hi: Long,
) : OfFrame

/** Price levels with buy and sell lots, as parallel arrays. */
class OfLevels(val price: LongArray, val buy: LongArray, val sell: LongArray) {
    val size: Int get() = price.size
}

/** One trade column (the bubbles): buy and sell lots per price in [t, t + d). */
class OfTrades(
    override val sym: String,
    val t: Long,
    val d: Long,
    val tick: Long,
    val rows: OfLevels,
) : OfFrame

/** One footprint bar. [o]..[c] are null when nothing traded. [final] once the bar has closed. */
class OfBar(
    override val sym: String,
    val t: Long,
    val d: Long,
    val tick: Long,
    val o: Long?,
    val h: Long?,
    val l: Long?,
    val c: Long?,
    val buy: Long,
    val sell: Long,
    /** Session cumulative delta at the bar's close (sessions are UTC days). */
    val cvd: Long,
    val n: Long,
    val final: Boolean,
    val rows: OfLevels,
) : OfFrame {
    val delta: Long get() = buy - sell
}

/** The ladder, rows descending by price. */
class OfDom(
    override val sym: String,
    val t: Long,
    val tick: Long,
    val bb: Long,
    val ba: Long,
    val price: LongArray,
    val bid: LongArray,
    val ask: LongArray,
    val sessionBuy: LongArray,
    val sessionSell: LongArray,
    val recentBuy: LongArray,
    val recentSell: LongArray,
) : OfFrame {
    val size: Int get() = price.size
}

data class OfPrint(
    val ms: Long,
    val venue: Int,
    /** 1 buy, -1 sell. */
    val side: Int,
    val price: Long,
    val lots: Long,
    val fills: Long,
    val levels: Long,
    val low: Long,
    val high: Long,
)

class OfTape(override val sym: String, val prints: List<OfPrint>) : OfFrame

data class OfMark(
    override val sym: String,
    /** large_lot, sweep, stop_run, iceberg, absorption or pulled. */
    val what: String,
    val t: Long,
    /** Venue, or -1 for the merged book. */
    val venue: Int,
    val p: Long,
    val q: Long,
    /** Aggressor: 1 buyers, -1 sellers, 0 none. */
    val aggressor: Int,
    /** "bid", "ask" or null. */
    val resting: String?,
    val lo: Long,
    val hi: Long,
    val n: Long,
) : OfFrame

data class OfVenueState(val id: Int, val state: String, val gaps: Long, val basis: Long, val ageMs: Long)

/** Tape speed: [pace] is "slow", "normal" or "fast"; the rates are trades per second over the short and long windows. */
data class OfPace(val pace: String, val shortTps: Double, val longTps: Double)

data class OfStatus(override val sym: String, val venues: List<OfVenueState>, val pace: OfPace? = null) : OfFrame

/** Everything before it was history; everything after is live. */
data class OfBacklogEnd(override val sym: String) : OfFrame

/** This phone fell behind and the hub dropped [dropped] frames for it. */
data class OfGap(override val sym: String, val dropped: Long) : OfFrame

/** The hub will not send order flow: "off", "unknown_symbol" or "not_running". */
data class OfRefused(override val sym: String, val reason: String) : OfFrame

object OrderFlowFrames {
    const val VERSION = 1L

    /** Every kind the chart asks for; tape is left out until something shows it. */
    val CHART_KINDS = listOf("heat", "trades", "bar", "dom", "mark", "status")

    fun parse(text: String): OfFrame? {
        val obj = runCatching { HubJson.parseToJsonElement(text) }.getOrNull() as? JsonObject ?: return null
        return parse(obj)
    }

    /** A stream frame already read as JSON; null for anything that is not a well-formed v1 order-flow frame. */
    fun parse(obj: JsonObject): OfFrame? = runCatching { read(obj) }.getOrNull()

    private class Bad : RuntimeException()

    private fun read(obj: JsonObject): OfFrame? {
        val type = obj.str("type") ?: return null
        if (type == "orderflow_refused") return OfRefused(obj.str("sym") ?: "", obj.str("reason") ?: "")
        if (type != "orderflow") return null
        if (obj.long("v") != VERSION) return null
        val sym = obj.str("sym") ?: return null
        return when (obj.str("k")) {
            "meta" -> OfMeta(
                sym = sym,
                source = obj.reqStr("source"),
                pd = obj.reqInt("pd"),
                qd = obj.reqInt("qd"),
                lot = obj.req("lot"),
                heatMs = obj.req("heat_ms"),
                barMs = obj.req("bar_ms"),
                venues = obj.reqArr("venues").map { v ->
                    val o = v as? JsonObject ?: throw Bad()
                    OfVenue(o.reqInt("id"), o.reqStr("label"))
                },
            )
            "heat" -> {
                val qs = obj.reqArr("q")
                val q = IntArray(qs.size) { i -> num(qs[i]).coerceIn(0L, Int.MAX_VALUE.toLong()).toInt() }
                OfHeat(sym, obj.req("t"), obj.req("d"), positive(obj.req("tick")), obj.req("p0"), q,
                    obj.req("bb"), obj.req("ba"), obj.req("bd"), obj.req("ad"), obj.req("lo"), obj.req("hi"))
            }
            "trades" -> OfTrades(sym, obj.req("t"), obj.req("d"), positive(obj.req("tick")), levels(obj.reqArr("r")))
            "bar" -> OfBar(
                sym = sym, t = obj.req("t"), d = obj.req("d"), tick = positive(obj.req("tick")),
                o = obj.nullableLong("o"), h = obj.nullableLong("h"), l = obj.nullableLong("l"), c = obj.nullableLong("c"),
                buy = obj.req("b"), sell = obj.req("s"), cvd = obj.req("cvd"), n = obj.req("n"),
                final = obj.req("f") == 1L,
                rows = levels(obj.reqArr("r")),
            )
            "dom" -> {
                val rows = obj.reqArr("r")
                val n = rows.size
                val price = LongArray(n); val bid = LongArray(n); val ask = LongArray(n)
                val sb = LongArray(n); val ss = LongArray(n); val rb = LongArray(n); val rs = LongArray(n)
                for (i in 0 until n) {
                    val r = rows[i] as? JsonArray ?: throw Bad()
                    if (r.size < 7) throw Bad()
                    price[i] = num(r[0]); bid[i] = num(r[1]); ask[i] = num(r[2])
                    sb[i] = num(r[3]); ss[i] = num(r[4]); rb[i] = num(r[5]); rs[i] = num(r[6])
                }
                OfDom(sym, obj.req("t"), positive(obj.req("tick")), obj.req("bb"), obj.req("ba"), price, bid, ask, sb, ss, rb, rs)
            }
            "tape" -> OfTape(sym, obj.reqArr("p").map { e ->
                val r = e as? JsonArray ?: throw Bad()
                if (r.size < 9) throw Bad()
                OfPrint(num(r[0]), num(r[1]).toInt(), num(r[2]).toInt(), num(r[3]), num(r[4]), num(r[5]), num(r[6]), num(r[7]), num(r[8]))
            })
            "mark" -> OfMark(
                sym = sym, what = obj.reqStr("what"), t = obj.req("t"), venue = obj.reqInt("x"),
                p = obj.req("p"), q = obj.req("q"), aggressor = obj.reqInt("a"),
                resting = obj.nullableStr("r"), lo = obj.req("lo"), hi = obj.req("hi"), n = obj.req("n"),
            )
            "status" -> OfStatus(sym, obj.reqArr("venues").map { v ->
                val o = v as? JsonObject ?: throw Bad()
                OfVenueState(o.reqInt("id"), o.reqStr("state"), o.req("gaps"), o.req("basis"), o.req("age"))
            }, pace(obj))
            "backlog_end" -> OfBacklogEnd(sym)
            "gap" -> OfGap(sym, obj.req("dropped"))
            else -> null
        }
    }

    /** The optional tape speed on a status frame; absent or malformed means no badge, never a bad frame. */
    private fun pace(obj: JsonObject): OfPace? {
        val word = obj.str("pace") ?: return null
        if (word != "slow" && word != "normal" && word != "fast") return null
        val s = (obj["tps_s"] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull ?: return null
        val l = (obj["tps_l"] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull ?: return null
        if (s < 0.0 || l < 0.0) return null
        return OfPace(word, s, l)
    }

    private fun levels(rows: JsonArray): OfLevels {
        val n = rows.size
        val p = LongArray(n); val b = LongArray(n); val s = LongArray(n)
        for (i in 0 until n) {
            val r = rows[i] as? JsonArray ?: throw Bad()
            if (r.size < 3) throw Bad()
            p[i] = num(r[0]); b[i] = num(r[1]); s[i] = num(r[2])
        }
        return OfLevels(p, b, s)
    }

    private fun positive(v: Long): Long = if (v > 0) v else throw Bad()

    /** A JSON number that is a whole number; a quoted number, null, array or fraction is refused. */
    private fun num(e: kotlinx.serialization.json.JsonElement?): Long {
        val p = e as? JsonPrimitive ?: throw Bad()
        if (p is JsonNull || p.isString) throw Bad()
        return p.longOrNull ?: throw Bad()
    }

    private fun JsonObject.long(k: String): Long? {
        val p = this[k] as? JsonPrimitive ?: return null
        if (p is JsonNull || p.isString) return null
        return p.longOrNull
    }

    private fun JsonObject.req(k: String): Long = num(this[k])
    private fun JsonObject.reqInt(k: String): Int {
        val v = req(k)
        if (v < Int.MIN_VALUE || v > Int.MAX_VALUE) throw Bad()
        return v.toInt()
    }

    private fun JsonObject.nullableLong(k: String): Long? {
        val e = this[k] ?: return null
        if (e is JsonNull) return null
        return num(e)
    }

    private fun JsonObject.str(k: String): String? {
        val p = this[k] as? JsonPrimitive ?: return null
        if (p is JsonNull || !p.isString) return null
        return p.content
    }

    private fun JsonObject.reqStr(k: String): String = str(k) ?: throw Bad()

    private fun JsonObject.nullableStr(k: String): String? {
        val e = this[k] ?: return null
        if (e is JsonNull) return null
        return str(k) ?: throw Bad()
    }

    private fun JsonObject.reqArr(k: String): JsonArray = this[k] as? JsonArray ?: throw Bad()
}

/** What the phone sends on `/v1/stream` to start and stop order flow (docs/ORDERFLOW.md, Hub interface). */
object OrderFlowMessages {
    const val UNSUBSCRIBE = """{"type":"orderflow_unsubscribe"}"""

    /** The most history the hub sends on subscribing. */
    const val MAX_BACK_S = 3600

    fun subscribe(sym: String, venues: List<Int>, kinds: List<String>, backS: Int): String = buildJsonObject {
        put("type", "orderflow_subscribe")
        put("sym", sym)
        put("venues", JsonArray(venues.distinct().sorted().map { JsonPrimitive(it) }))
        put("kinds", JsonArray(kinds.distinct().map { JsonPrimitive(it) }))
        put("back_s", backS.coerceIn(0, MAX_BACK_S))
    }.toString()

    fun unsubscribe(): String = UNSUBSCRIBE
}
