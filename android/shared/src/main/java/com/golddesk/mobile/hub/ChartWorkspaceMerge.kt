package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.Pt
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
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
    const val VOLUME_BOX = "chart_volume_box"
    const val STUDY_BOXES = "chart_study_boxes"
    const val TRADE_BAR = "chart_trade_bar"
    const val HIDDEN = "chart_hidden"
    const val SHOW = "chart_show"
    const val STUDY_VALUES = "chart_study_settings"
    const val PINE_OFF = "pine_off"

    fun merge(base: JsonObject?, local: JsonObject, remote: JsonObject): JsonObject {
        val out = settings(base, local, remote)
        val mine = local[PINE_OFF] ?: return out
        // Last: a script on the chart, here or elsewhere, is not on the shelf too.
        val shelf = shelf(base?.get(PINE_OFF), mine, remote[PINE_OFF], (out["pine_scripts"] as? JsonArray).orEmpty().mapNotNull(PineShelf::id).toSet())
        return if (shelf == null) out else JsonObject(out + (PINE_OFF to shelf))
    }

    private fun settings(base: JsonObject?, local: JsonObject, remote: JsonObject): JsonObject = buildJsonObject {
        for ((k, v) in remote) put(k, v)
        for ((k, mine) in local) {
            val theirs = remote[k]
            val was = base?.get(k)
            when {
                k == PINE_OFF -> {}
                k == VOLUME_BOX || k == TRADE_BAR -> place(was, mine, theirs)?.let { put(k, it) }
                k == STUDY_BOXES || k == SHOW -> byName(was, mine, theirs)?.let { put(k, it) }
                k == STUDY_VALUES -> values(was, mine, theirs)?.let { put(k, it) }
                k == HIDDEN -> names(was, mine, theirs)?.let { put(k, it) }
                theirs == null -> put(k, mine)
                was == null || was == mine -> put(k, theirs)
                k in TOKEN_KEYS -> put(k, tokens(was, mine, theirs))
                mine is JsonArray && theirs is JsonArray && was is JsonArray -> put(k, list(was, mine, theirs))
                else -> put(k, mine)
            }
        }
    }

    /** Null and a missing key both mean the standard place, so neither may bring back a box that was put away. */
    private fun place(was: JsonElement?, mine: JsonElement, theirs: JsonElement?): JsonElement? = when {
        was == null -> theirs ?: mine.takeIf { it !is JsonNull }
        was == mine -> theirs
        mine is JsonNull && theirs == null -> null
        else -> mine
    }

    /** Name by name: only the ones changed here since [was] are laid over theirs. */
    private fun byName(was: JsonElement?, mine: JsonElement, theirs: JsonElement?): JsonElement? {
        val here = (mine as? JsonObject).orEmpty()
        val there = (theirs as? JsonObject).orEmpty()
        val out = LinkedHashMap(there)
        if (was == null) for ((k, v) in here) out.putIfAbsent(k, v)
        else {
            val before = (was as? JsonObject).orEmpty()
            for (k in before.keys + here.keys) if (before[k] != here[k]) here[k]?.let { out[k] = it } ?: out.remove(k)
        }
        return if (out == there) theirs else JsonObject(out)
    }

    /** Study by study, and in each one setting by setting: two lengths changed on two devices are both kept. */
    private fun values(was: JsonElement?, mine: JsonElement, theirs: JsonElement?): JsonElement? {
        val here = (mine as? JsonObject).orEmpty(); val there = (theirs as? JsonObject).orEmpty(); val before = (was as? JsonObject).orEmpty()
        val none = JsonObject(emptyMap())
        val out = LinkedHashMap(there)
        for (k in before.keys + here.keys) {
            if (was == null) { here[k]?.let { out.putIfAbsent(k, it) }; continue }
            if (before[k] == here[k]) continue
            val parts = listOf(before[k], here[k], there[k])
            val one = if (parts.all { it == null || it is JsonObject }) byName(before[k] ?: none, here[k] ?: none, there[k]).takeIf { (it as? JsonObject)?.isEmpty() != true } else here[k]
            if (one == null) out.remove(k) else out[k] = one
        }
        return if (out == there) theirs else JsonObject(out)
    }

    /** Hidden here and hidden elsewhere are both kept; anything that is not a list counts as an empty one. */
    private fun names(was: JsonElement?, mine: JsonElement, theirs: JsonElement?): JsonElement? {
        val here = (mine as? JsonArray) ?: JsonArray(emptyList())
        val there = (theirs as? JsonArray) ?: JsonArray(emptyList())
        val out = if (was == null) JsonArray((there + here).distinct()) else list((was as? JsonArray) ?: JsonArray(emptyList()), here, there)
        return if (out.toSet() == there.toSet()) theirs else out
    }

    /** Newest first, so what was taken off here goes on top and the oldest is the one that falls off the end. */
    private fun shelf(was: JsonElement?, mine: JsonElement, theirs: JsonElement?, onChart: Set<String>): JsonElement? {
        fun key(v: JsonElement): Any = PineShelf.id(v) ?: v
        val before = (was as? JsonArray).orEmpty().associateBy(::key)
        val here = (mine as? JsonArray).orEmpty().associateBy(::key)
        val there = (theirs as? JsonArray).orEmpty()
        val known = there.map(::key).toSet()
        val added = here.filter { (k, v) -> k !in known && before[k] != v }.values
        val kept = there.filter { key(it) !in before || key(it) in here }
            .map { v -> here[key(v)]?.takeIf { was != null && before[key(v)] != it } ?: v }
        val out = (added + kept).filter { PineShelf.id(it) !in onChart }.take(PineShelf.MAX)
        return if (out == there) theirs else JsonArray(out)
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
