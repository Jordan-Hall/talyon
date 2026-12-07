package com.golddesk.mobile.orderflow

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put

/** A divergence the engine reported: [index] is its swing bar in the request's bars; [bullish] or bearish. */
data class DivergenceMark(val index: Int, val bullish: Boolean)

/** The `divergence` op's reply as marks on the bars. Bad or empty input gives no marks. */
object DivergenceMarks {
    fun parse(text: String?): List<DivergenceMark> {
        if (text.isNullOrBlank()) return emptyList()
        return runCatching { read(Json.parseToJsonElement(text)) }.getOrNull() ?: emptyList()
    }

    /** The engine request for the divergences of [bars], oldest first, with the engine's default pivot. */
    fun request(bars: List<OfBar>): String = buildJsonObject {
        put("op", "divergence")
        put("bars", buildJsonArray { bars.forEach { add(barFrameJson(it)) } })
    }.toString()

    private fun read(root: JsonElement): List<DivergenceMark> {
        val obj = root as? JsonObject ?: return emptyList()
        if ((obj["ok"] as? JsonPrimitive)?.booleanOrNull != true) return emptyList()
        val raw = obj["divergences"] as? JsonArray ?: return emptyList()
        return raw.mapNotNull { e ->
            val o = e as? JsonObject ?: return@mapNotNull null
            val index = (o["index"] as? JsonPrimitive)?.intOrNull ?: return@mapNotNull null
            when ((o["kind"] as? JsonPrimitive)?.content) {
                "bull" -> DivergenceMark(index, bullish = true)
                "bear" -> DivergenceMark(index, bullish = false)
                else -> null
            }
        }
    }
}
