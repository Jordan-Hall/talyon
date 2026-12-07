package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.ScaleMode
import com.golddesk.mobile.chart.SubChart
import java.util.UUID
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import com.golddesk.mobile.data.DefaultMarkets

/** A saved view as the list shows it. */
data class SavedView(val id: String, val name: String, val symbol: String, val timeframe: String, val scriptCount: Int = 0)

/** What a saved view puts on this phone's chart. */
data class SavedChart(
    val symbol: String,
    val timeframe: String,
    val lineChart: Boolean,
    val scale: ScaleMode,
    val indicators: String,
    val subCharts: String,
    val studies: Set<String>,
    val volume: String,
    val pineScripts: List<SyncedPineChartScript>? = null,
)

/**
 * Saved views in the keys every app shares (web/src/chart/workspace.ts). A view
 * is changed in place, so what only another app can show stays in it. The
 * phone's own studies sit beside the views, because the other apps write a view
 * back with only the fields they know.
 */
object SavedViews {
    const val MAX = 40
    const val MAX_NAME = 60
    private const val PHONE = "phone_charts"

    // Kept in the chart's panes here. The other apps hold them with the engine's studies.
    private val PANE_STUDIES = mapOf(SubChart.STOCH to "stoch:14", SubChart.ADX to "adx:14", SubChart.CVD to "cvd:1")
    private val NOT_STUDIES = setOf("supertrend", "tpo")
    private val FRAMES = setOf("M1", "M5", "M15", "M30", "H1", "H4", "D1")

    fun list(saved: JsonObject): List<SavedView> = entries(saved).map {
        val scCount = ((it["pineScripts"] as? JsonArray) ?: (it["pine_scripts"] as? JsonArray))?.size ?: 0
        SavedView(text(it, "id"), text(it, "name"), symbolOf(it), text(it, "timeframe").trim().uppercase().ifEmpty { "M15" }, scCount)
    }

    fun active(saved: JsonObject): String? = text(saved, "activeViewId").takeIf { it.isNotEmpty() && find(saved, it) != null }

    /** Over the view with [id], or a new one. Null when there are already [MAX], or that view is gone. */
    fun save(saved: JsonObject, id: String?, name: String, chart: SavedChart, nowMs: Long): JsonObject? {
        val title = name.trim().take(MAX_NAME)
        if (title.isEmpty()) return null
        val all = views(saved)
        val old = if (id == null) null else find(saved, id) ?: return null
        if (old == null && all.size >= MAX) return null
        val key = id ?: ("v-" + UUID.randomUUID().toString().replace("-", "").take(12))
        val market = ChartWorkspaceMerge.marketKey(chart.symbol)
        val on = Indicator.parse(chart.indicators).map { it.id }.toSet()
        val subs = SubChart.parse(chart.subCharts).map { it.kind }
        val osc = listOf(SubChart.RSI, SubChart.MACD, SubChart.ATR).firstOrNull { it in subs } ?: "none"
        val style = text(old, "style")
        val view = buildJsonObject {
            old?.forEach { (k, v) -> put(k, v) }
            put("id", key)
            put("name", title)
            put("symbol", market)
            put("timeframe", chart.timeframe)
            // Hollow and Heikin Ashi candles are candles here; a choice made elsewhere stays.
            put("style", if (chart.lineChart) (if (style == "area") "area" else "line") else style.takeIf { it.isNotEmpty() && it != "line" && it != "area" } ?: "candles")
            put("scaleMode", chart.scale.wire)
            put("overlays", buildJsonObject {
                (old?.get("overlays") as? JsonObject ?: JsonObject(mapOf("levels" to JsonPrimitive(true)))).forEach { (k, v) -> put(k, v) }
                put("ema20", "ema:20" in on || "ema:21" in on)
                put("ema50", "ema:50" in on)
                put("ema200", "ema:200" in on)
                put("sma20", "sma:20" in on)
                put("bollinger", on.any { it.startsWith("bb:") })
                put("vwap", on.any { it.startsWith("vwap:") })
                put("supertrend", "supertrend" in chart.studies)
            })
            put("oscPane", osc)
            put("studies", JsonArray(((chart.studies - NOT_STUDIES) + subs.filter { it in PANE_STUDIES }).sorted().map { JsonPrimitive(it) }))
            chart.pineScripts?.let { scripts ->
                val encoded = ChartWorkspaceSync.encodePineScripts(scripts)
                runCatching { HubJson.parseToJsonElement(encoded) }.getOrNull()?.let { put("pineScripts", it) }
            }
            put("volumeDock", chart.volume.lowercase())
            put("drawings", (saved["drawings"] as? JsonObject)?.get(market) as? JsonArray ?: JsonArray(emptyList()))
            put("updatedMs", nowMs)
        }
        val next = if (old == null) listOf(view) + all else all.map { if (it === old) view else it }
        val kept = (saved[PHONE] as? JsonObject).orEmpty().filterKeys { k -> next.any { text(it as? JsonObject, "id") == k } }
        return JsonObject(saved + mapOf(
            "views" to JsonArray(next),
            "activeViewId" to JsonPrimitive(key),
            PHONE to JsonObject(kept + (key to buildJsonObject {
                put("at", nowMs)
                put("indicators", chart.indicators)
                put("sub_charts", chart.subCharts)
                put("studies", JsonArray(chart.studies.sorted().map { JsonPrimitive(it) }))
            })),
        ))
    }

    fun delete(saved: JsonObject, id: String): JsonObject {
        if (find(saved, id) == null) return saved
        val out = saved.toMutableMap()
        out["views"] = JsonArray(views(saved).filter { text(it as? JsonObject, "id") != id })
        if (text(saved, "activeViewId") == id) out["activeViewId"] = JsonNull
        for (k in listOf(PHONE, "desktop_windows")) (saved[k] as? JsonObject)?.let { out[k] = JsonObject(it - id) }
        return JsonObject(out)
    }

    /** Marked as the one in use, with its own drawings put back beside what is drawn there now. Null when it is gone. */
    fun open(saved: JsonObject, id: String): JsonObject? {
        val o = find(saved, id) ?: return null
        val out = saved.toMutableMap()
        out["activeViewId"] = JsonPrimitive(id)
        val kept = (o["drawings"] as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
        val all = saved["drawings"] as? JsonObject ?: JsonObject(emptyMap())
        val market = ChartWorkspaceMerge.marketKey(symbolOf(o))
        val now = (all[market] as? JsonArray).orEmpty()
        val ids = now.map { text(it as? JsonObject, "id") }.toMutableSet()
        // A drawing moved since stays where it was moved to.
        val back = kept.filter { ids.add(text(it, "id")) }
        if (back.isNotEmpty()) out["drawings"] = JsonObject(all + (market to JsonArray(now + back)))
        return JsonObject(out)
    }

    fun drawings(saved: JsonObject, id: String): List<JsonObject> =
        (find(saved, id)?.get("drawings") as? JsonArray).orEmpty().filterIsInstance<JsonObject>()

    fun chart(saved: JsonObject, id: String): SavedChart? {
        val o = find(saved, id) ?: return null
        val on = o["overlays"] as? JsonObject
        fun has(k: String, otherwise: Boolean = false) = (on?.get(k) as? JsonPrimitive)?.booleanOrNull ?: otherwise
        val frame = text(o, "timeframe").trim().uppercase()
        val shared = (o["studies"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            .filter { k -> k.isNotEmpty() && k.all { it.isLetterOrDigit() || it == '_' } && k !in NOT_STUDIES }
        val viewPineRaw = (o["pineScripts"] as? JsonArray) ?: (o["pine_scripts"] as? JsonArray)
        val viewPine = viewPineRaw?.let { ChartWorkspaceSync.decodePineScripts(it.toString()) }
        val base = SavedChart(
            symbol = symbolOf(o),
            timeframe = frame.ifEmpty { "M15" },
            lineChart = text(o, "style").let { it == "line" || it == "area" },
            scale = ScaleMode.fromWire(text(o, "scaleMode")),
            indicators = listOfNotNull(
                "ema:20".takeIf { has("ema20", true) }, "ema:50".takeIf { has("ema50") }, "ema:200".takeIf { has("ema200") },
                "sma:20".takeIf { has("sma20") }, "bb:20".takeIf { has("bollinger") }, "vwap:1".takeIf { has("vwap") },
            ).joinToString(","),
            subCharts = (listOfNotNull(text(o, "oscPane").takeIf { it in setOf("rsi", "macd", "atr") }?.let { "$it:14" }) + shared.mapNotNull { PANE_STUDIES[it] }).joinToString(","),
            studies = (shared.filter { it !in PANE_STUDIES } + listOfNotNull("supertrend".takeIf { has("supertrend") })).toSet(),
            volume = text(o, "volumeDock").uppercase().takeIf { it in setOf("LEFT", "RIGHT", "BOTTOM", "OFF") } ?: "RIGHT",
            pineScripts = viewPine,
        )
        // What this phone saved with it, unless another app has saved over it since.
        val mine = (saved[PHONE] as? JsonObject)?.get(id) as? JsonObject
        if (mine != null && long(mine, "at") != null && long(mine, "at") == long(o, "updatedMs")) return base.copy(
            indicators = text(mine, "indicators"),
            subCharts = text(mine, "sub_charts"),
            studies = (mine["studies"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }.toSet(),
        )
        return base.copy(timeframe = frame.takeIf { it in FRAMES } ?: "M15")
    }

    /** Views made on this phone before signing in, added to the member's own, and what did not fit. */
    fun adopt(saved: JsonObject, local: JsonObject): Pair<JsonObject, JsonObject> {
        var out = saved
        var left = local
        for (o in entries(local)) {
            val id = text(o, "id")
            if (find(out, id) == null) {
                val all = views(out)
                if (all.size >= MAX) break
                val next = out.toMutableMap()
                next["views"] = JsonArray(all + o)
                ((local[PHONE] as? JsonObject)?.get(id))?.let { next[PHONE] = JsonObject((out[PHONE] as? JsonObject).orEmpty() + (id to it)) }
                out = JsonObject(next)
            }
            left = delete(left, id)
        }
        return out to left
    }

    fun parse(raw: String): JsonObject = runCatching { HubJson.parseToJsonElement(raw).jsonObject }.getOrNull() ?: JsonObject(emptyMap())

    private fun views(saved: JsonObject): List<JsonElement> = saved["views"] as? JsonArray ?: emptyList()
    private fun entries(saved: JsonObject) = views(saved).filterIsInstance<JsonObject>().filter { text(it, "id").isNotEmpty() && text(it, "name").isNotEmpty() }
    private fun find(saved: JsonObject, id: String) = entries(saved).firstOrNull { text(it, "id") == id }
    private fun symbolOf(o: JsonObject) = text(o, "symbol").trim().uppercase().takeIf { it.length in 1..24 } ?: DefaultMarkets.FIRST
    private fun text(o: JsonObject?, k: String) = (o?.get(k) as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
    private fun long(o: JsonObject, k: String) = (o[k] as? JsonPrimitive)?.longOrNull
}

/** The views where they are kept: the member's own on the hub when signed in, this phone until then. */
class SavedViewsStore(
    private val client: HubClient?,
    private val user: () -> Long?,
    private val readLocal: () -> String,
    private val writeLocal: (String) -> Unit,
) {
    val signedIn: Boolean get() = client != null && user() != null

    fun local(): JsonObject = SavedViews.parse(readLocal())

    suspend fun load(): JsonObject = if (signedIn) ChartWorkspaceSync.parseEnvelope(client!!.chartWorkspaceJson()).rawWorkspace else local()

    /** Makes one change and keeps it, starting again from the newest when another app saved first. Null when [change] refused. */
    suspend fun edit(change: (JsonObject) -> JsonObject?): JsonObject? {
        val member = user()
        if (client == null || member == null) {
            val next = change(local()) ?: return null
            writeLocal(next.toString())
            return next
        }
        var attempt = 0
        while (true) {
            val remote = ChartWorkspaceSync.parseEnvelope(client.chartWorkspaceJson())
            // Signed out, or someone else signed in, while it was on the way: never write into theirs.
            if (user() != member) throw HubError.signedOut("Sign in to use your saved views")
            val next = change(remote.rawWorkspace) ?: return null
            if (next == remote.rawWorkspace) return next
            try {
                client.putChartWorkspaceJson(remote.version, next)
                return next
            } catch (e: HubError) {
                if (e.code != 409 || ++attempt > 2) throw e
            }
        }
    }

    suspend fun adopt(): JsonObject? {
        if (!signedIn) return null
        val mine = local()
        var left = mine
        val saved = edit { s -> SavedViews.adopt(s, mine).also { left = it.second }.first }
        writeLocal(left.toString())
        return saved
    }
}
