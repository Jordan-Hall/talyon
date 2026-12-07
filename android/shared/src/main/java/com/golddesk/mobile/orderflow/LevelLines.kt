package com.golddesk.mobile.orderflow

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** One session level: its price in plain price, and the name drawn at the chart's right edge. */
data class LevelLine(val price: Double, val label: String)

/** A level that falls inside the visible range: its height in plot pixels, and its name. */
data class PlacedLevel(val y: Float, val label: String)

/**
 * The session levels from the `levels` op, on the chart's prices. The latest completed session gives its
 * POC, VAH and VAL; every earlier session whose POC is still naked (never traded through since) gives an nPOC.
 */
object LevelLines {
    /** Reads a `levels` op's reply, shifting prices by [offset]. Bad or empty input gives no lines. */
    fun parse(text: String?, pd: Int, offset: Double = 0.0): List<LevelLine> {
        if (text.isNullOrBlank()) return emptyList()
        return runCatching { read(Json.parseToJsonElement(text), pd, offset) }.getOrNull() ?: emptyList()
    }

    /**
     * The lines inside the visible price range [priceMin]..[priceMax] (both ends included), each at its
     * height in a plot [plotHeight] pixels tall. Lines outside the range are dropped.
     */
    fun place(lines: List<LevelLine>, priceMin: Double, priceMax: Double, plotHeight: Float): List<PlacedLevel> =
        lines.filter { it.price.isFinite() && it.price >= priceMin && it.price <= priceMax }
            .map { PlacedLevel(yOf(it.price, priceMin, priceMax, plotHeight), it.label) }

    /** The chart's own price-to-height mapping: the top of the range is 0, the bottom is [plotHeight]. */
    fun yOf(price: Double, priceMin: Double, priceMax: Double, plotHeight: Float): Float {
        val span = (priceMax - priceMin).takeIf { it > 0 } ?: 1.0
        return (plotHeight - (price - priceMin) / span * plotHeight).toFloat()
    }

    /** The engine request for the levels of [bars], oldest first, with UTC days as sessions. */
    fun request(bars: List<OfBar>): String = buildJsonObject {
        put("op", "levels"); put("session_ms", ProfileRequests.DAY_MS)
        put("bars", buildJsonArray { bars.forEach { add(barFrameJson(it)) } })
    }.toString()

    private class Session(val start: Long, val poc: Long?, val vah: Long?, val low: Long?, val naked: Boolean)

    private fun read(root: JsonElement, pd: Int, offset: Double): List<LevelLine> {
        val obj = root as? JsonObject ?: return emptyList()
        if ((obj["ok"] as? JsonPrimitive)?.booleanOrNull != true) return emptyList()
        val raw = obj["levels"] as? JsonArray ?: return emptyList()
        val sessions = raw.mapNotNull { e ->
            val o = e as? JsonObject ?: return@mapNotNull null
            val start = o.long("day_start") ?: return@mapNotNull null
            Session(start, o.long("poc"), o.long("vah"), o.long("val"), (o["naked"] as? JsonPrimitive)?.booleanOrNull == true)
        }
        val latest = sessions.maxByOrNull { it.start } ?: return emptyList()
        val out = ArrayList<LevelLine>()
        fun add(units: Long?, label: String) {
            if (units != null) out += LevelLine(OrderFlowAlign.price(units, pd) + offset, label)
        }
        for (s in sessions) {
            if (s === latest) {
                add(s.poc, if (s.naked) "nPOC" else "POC")
                add(s.vah, "VAH")
                add(s.low, "VAL")
            } else if (s.naked) {
                add(s.poc, "nPOC")
            }
        }
        return out
    }

    private fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.longOrNull
}

/** A bar as the engine's bar frame reads it: the same shape the footprint, profile and divergence requests send. */
internal fun barFrameJson(b: OfBar): JsonObject = buildJsonObject {
    put("t", b.t); put("d", b.d); put("tick", b.tick)
    put("o", b.o); put("h", b.h); put("l", b.l); put("c", b.c)
    put("cvd", b.cvd); put("n", b.n)
    put("r", buildJsonArray {
        for (i in 0 until b.rows.size) {
            add(buildJsonArray { add(JsonPrimitive(b.rows.price[i])); add(JsonPrimitive(b.rows.buy[i])); add(JsonPrimitive(b.rows.sell[i])) })
        }
    })
}
