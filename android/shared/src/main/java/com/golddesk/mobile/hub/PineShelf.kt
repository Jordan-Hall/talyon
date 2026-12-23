package com.golddesk.mobile.hub

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * The member's own scripts that were taken off the chart, saved as `pine_off`:
 * the same shape as `pine_scripts`, newest first. They stay in My scripts until
 * they are deleted for good.
 */
object PineShelf {
    const val MAX = 24
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    fun id(v: JsonElement): String? = ((v as? JsonObject)?.get("id") as? JsonPrimitive)?.contentOrNull

    private fun entries(raw: String): JsonArray =
        (runCatching { json.parseToJsonElement(raw) }.getOrNull() as? JsonArray) ?: JsonArray(emptyList())

    /** One that cannot be read is left out here and kept in what is saved. */
    fun read(raw: String): List<SyncedPineChartScript> = entries(raw).take(MAX)
        .mapNotNull { runCatching { json.decodeFromJsonElement(SyncedPineChartScript.serializer(), it) }.getOrNull() }

    /** [raw] with these put on the shelf, and those now on the chart taken from it. */
    fun shelve(raw: String, off: List<SyncedPineChartScript>, onChart: Collection<String>): String {
        val skip = off.map { it.id }.toSet() + onChart
        val kept = entries(raw).filter { id(it) !in skip }
        return JsonArray((off.map { json.encodeToJsonElement(SyncedPineChartScript.serializer(), it) } + kept).take(MAX)).toString()
    }
}
