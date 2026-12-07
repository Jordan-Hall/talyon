package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.Pt
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.put

/**
 * This phone's chart put together with what another app saved meanwhile. [base]
 * is what this phone had at its last sync, so only what changed here since is
 * laid over the remote copy: two devices editing at once keep both changes.
 */
object ChartWorkspaceMerge {
    private val TOKEN_KEYS = setOf("indicators", "sub_charts")

    fun merge(base: JsonObject?, local: JsonObject, remote: JsonObject): JsonObject = buildJsonObject {
        for ((k, v) in remote) put(k, v)
        for ((k, mine) in local) {
            val theirs = remote[k]
            val was = base?.get(k)
            when {
                theirs == null -> put(k, mine)
                was == null || was == mine -> put(k, theirs)
                k in TOKEN_KEYS -> put(k, tokens(was, mine, theirs))
                mine is JsonArray && theirs is JsonArray && was is JsonArray -> put(k, list(was, mine, theirs))
                else -> put(k, mine)
            }
        }
    }

    private fun split(v: JsonElement) = JsonArray(
        (v as? JsonPrimitive)?.contentOrNull.orEmpty().split(",").map { it.trim() }.filter { it.isNotEmpty() }.map { JsonPrimitive(it) },
    )

    private fun tokens(was: JsonElement, mine: JsonElement, theirs: JsonElement) =
        JsonPrimitive(list(split(was), split(mine), split(theirs)).joinToString(",") { (it as JsonPrimitive).content })

    /** Entries with an id are matched by it, the rest by their whole value. */
    private fun list(was: JsonArray, mine: JsonArray, theirs: JsonArray): JsonArray {
        fun key(v: JsonElement) = (v as? JsonObject)?.get("id") ?: v
        val before = was.associateBy(::key)
        val here = mine.associateBy(::key)
        val out = LinkedHashMap<JsonElement, JsonElement>()
        for (v in theirs) if (key(v) !in before || key(v) in here) out[key(v)] = v
        for ((k, v) in here) if (before[k] != v) out[k] = v
        return JsonArray(out.values.toList())
    }

    // ---- drawings: `drawings` is {MARKET: [{id, tool, points, color, text, ...}]} ----

    /** XAUUSD+ and XAUUSDm are the same market as XAUUSD. The web app uses the same rule. */
    fun marketKey(symbol: String): String =
        Regex("^[A-Z0-9]{3,}").find(symbol.trim())?.value ?: symbol.trim().uppercase()

    fun encode(d: Drawing): JsonObject = buildJsonObject {
        put("id", d.id)
        put("tool", d.kind.wire)
        put("points", JsonArray(d.points.map { p -> buildJsonObject { put("time", p.time); put("price", p.price) } }))
        put("color", "#%06x".format(d.color and 0xFFFFFF))
        put("text", d.text)
        put("width", d.width)
        put("locked", d.locked)
        put("alert", d.alert)
        put("timeframe", d.timeframe)
        put("source", d.source)
        put("private", d.keepPrivate)
    }

    /** Null for a tool or shape this app does not know; it stays in the workspace untouched. */
    fun decode(v: JsonElement, symbol: String): Drawing? {
        val o = v as? JsonObject ?: return null
        fun prim(k: String) = o[k] as? JsonPrimitive
        val id = prim("id")?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
        val kind = DrawKind.entries.firstOrNull { it.wire == prim("tool")?.contentOrNull } ?: return null
        val points = (o["points"] as? JsonArray)?.map { p ->
            val po = p as? JsonObject ?: return null
            Pt((po["time"] as? JsonPrimitive)?.doubleOrNull?.toLong() ?: return null, (po["price"] as? JsonPrimitive)?.doubleOrNull ?: return null)
        } ?: return null
        if (points.size < kind.points) return null
        val colour = prim("color")?.contentOrNull?.removePrefix("#")?.takeIf { it.length == 6 }?.toLongOrNull(16)
        return Drawing(
            id = id, symbol = symbol, kind = kind, points = points,
            color = 0xFF000000L or (colour ?: 0xE0B25CL),
            width = prim("width")?.floatOrNull ?: 2f,
            locked = prim("locked")?.booleanOrNull ?: false,
            alert = prim("alert")?.booleanOrNull ?: false,
            timeframe = prim("timeframe")?.contentOrNull.orEmpty(),
            text = prim("text")?.contentOrNull.orEmpty(),
            source = prim("source")?.contentOrNull ?: "manual",
            keepPrivate = prim("private")?.booleanOrNull ?: false,
        )
    }

    data class DrawingChanges(val saved: List<JsonElement>, val put: List<Drawing>, val delete: List<String>)

    /** [base] is this phone's drawings as they were after the last sync; null before the first one, which deletes nothing. */
    fun mergeDrawings(base: JsonArray?, local: List<Drawing>, remote: List<JsonElement>, symbol: String): DrawingChanges {
        fun id(v: JsonElement) = ((v as? JsonObject)?.get("id") as? JsonPrimitive)?.contentOrNull
        val before = base.orEmpty().associateBy(::id)
        val here = local.associateBy { it.id }
        val saved = LinkedHashMap<Any, JsonElement>()
        for (v in remote) {
            val i = id(v)
            // Gone from this phone since the last sync: the user deleted it here.
            if (i != null && i in before && i !in here) continue
            saved[i ?: v] = v
        }
        for (d in local) {
            val now = encode(d)
            if (before[d.id] == now) continue
            if (base == null && d.id in saved) continue
            saved[d.id] = JsonObject((saved[d.id] as? JsonObject).orEmpty() + now)
        }
        val put = saved.values.mapNotNull { decode(it, symbol) }.filter { d -> here[d.id]?.let { encode(it) } != encode(d) }
        val delete = here.keys.filter { it !in saved.keys }
        return DrawingChanges(saved.values.toList(), put, delete)
    }
}
