package com.golddesk.mobile.hub

import android.content.Context
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.data.Prefs
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/**
 * Cross-platform saved custom Pine Script chart indicator/overlay entry.
 * Matches `pine_scripts` in `GET/PUT /v1/me/chart-workspace` verbatim across Web, Android, Desktop, and iOS.
 */
@Serializable
data class SyncedPineChartScript(
    val id: String,
    val title: String,
    val source: String,
    val inputs: JsonObject = JsonObject(emptyMap()),
    val enabled: Boolean = true,
    val overlay: Boolean = true,
)

/**
 * 2-way cloud sync for chart workspaces (indicators, sub-charts, overlays,
 * custom Pine chart scripts, chart layout/split, favourite timeframes, study settings)
 * through `GET/PUT /v1/me/chart-workspace`.
 */
@Serializable
data class ChartWorkspacePayload(
    val indicators: String = "",
    @SerialName("sub_charts") val subCharts: String = "",
    val overlays: List<String> = emptyList(),
    @SerialName("study_settings") val studySettings: String = "",
    @SerialName("chart_split") val chartSplit: String = "",
    @SerialName("favourite_timeframes") val favouriteTimeframes: List<String> = emptyList(),
    @SerialName("custom_timeframes") val customTimeframes: List<String> = emptyList(),
    @SerialName("volume_placement") val volumePlacement: String = "off",
    @SerialName("htf_overlays") val htfOverlays: List<String> = emptyList(),
    @SerialName("line_chart") val lineChart: Boolean = false,
    @SerialName("chart_compare") val chartCompare: String = "",
    @SerialName("rust_studies") val rustStudies: List<String> = emptyList(),
    @SerialName("pine_scripts") val pineScripts: List<SyncedPineChartScript> = emptyList(),
)

data class ChartWorkspaceEnvelope(
    val version: Long,
    val updatedMs: Long,
    val payload: ChartWorkspacePayload,
    val rawWorkspace: JsonObject = JsonObject(emptyMap()),
)

object ChartWorkspaceSync {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
    private val mutex = Mutex()

    fun decodePineScripts(raw: String): List<SyncedPineChartScript> =
        runCatching { json.decodeFromString<List<SyncedPineChartScript>>(raw) }
            .getOrDefault(emptyList())
            .take(24)

    fun encodePineScripts(list: List<SyncedPineChartScript>): String =
        json.encodeToString(kotlinx.serialization.builtins.ListSerializer(SyncedPineChartScript.serializer()), list.take(24))

    fun captureLocal(prefs: Prefs): ChartWorkspacePayload = ChartWorkspacePayload(
        indicators = prefs.indicators,
        subCharts = prefs.subCharts,
        overlays = prefs.overlays.sorted(),
        studySettings = prefs.studySettings.encode(),
        chartSplit = prefs.chartSplit,
        favouriteTimeframes = prefs.chartFavouriteTimeframes,
        customTimeframes = prefs.chartCustomTimeframes,
        volumePlacement = prefs.chartVolumePlacement,
        lineChart = prefs.lineChart,
        chartCompare = prefs.chartCompare,
        rustStudies = prefs.rustStudies.sorted(),
        pineScripts = decodePineScripts(prefs.pineChartScriptsJson),
    )

    fun applyToLocal(prefs: Prefs, ws: ChartWorkspacePayload) {
        prefs.indicators = ws.indicators
        prefs.subCharts = ws.subCharts
        prefs.overlays = ws.overlays.toSet()
        if (ws.studySettings.isNotBlank()) {
            prefs.studySettings = com.golddesk.mobile.chart.StudySettings.decode(ws.studySettings)
        }
        prefs.chartSplit = ws.chartSplit
        if (ws.favouriteTimeframes.isNotEmpty()) prefs.chartFavouriteTimeframes = ws.favouriteTimeframes
        prefs.chartCustomTimeframes = ws.customTimeframes
        prefs.chartVolumePlacement = ws.volumePlacement
        prefs.lineChart = ws.lineChart
        prefs.chartCompare = ws.chartCompare
        prefs.rustStudies = ws.rustStudies.toSet()
        prefs.pineChartScriptsJson = encodePineScripts(ws.pineScripts)
    }

    fun parseEnvelope(raw: String): ChartWorkspaceEnvelope {
        val root = json.parseToJsonElement(raw).jsonObject
        val wsObj = root["workspace"]?.jsonObject ?: root
        val version = wsObj["version"]?.jsonPrimitive?.longOrNull ?: 0L
        val updatedMs = wsObj["updated_ms"]?.jsonPrimitive?.longOrNull ?: 0L
        val inner = wsObj["workspace"]?.jsonObject ?: JsonObject(emptyMap())
        val payload = runCatching { json.decodeFromJsonElement(ChartWorkspacePayload.serializer(), inner) }
            .getOrDefault(ChartWorkspacePayload())
        return ChartWorkspaceEnvelope(version, updatedMs, payload, inner)
    }

    /** The drawings of the market on screen, in the engine. [list] fails rather than answer "none" when it cannot read. */
    class Drawings(
        val account: String,
        val symbol: String,
        val list: suspend () -> List<Drawing>,
        val put: suspend (Drawing) -> Unit,
        val delete: suspend (String) -> Unit,
    )

    private val _changed = MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    /** Another app saved the chart: whatever is showing it should [sync]. */
    val changed: SharedFlow<Unit> = _changed

    fun onRemoteNotice() { _changed.tryEmit(Unit) }

    private fun encode(ws: ChartWorkspacePayload) = JsonObject(
        json.encodeToJsonElement(ChartWorkspacePayload.serializer(), ws).jsonObject - "htf_overlays",
    )

    /**
     * Brings this phone and the account's saved chart together, signed in to the
     * brand hub. True when something on this phone changed.
     */
    suspend fun sync(context: Context, prefs: Prefs, drawings: Drawings? = null): Boolean = mutex.withLock {
        val hub = HubRuntime.session(context)?.takeIf { it.auth.signedIn } ?: return false
        val user = (hub.auth.state.value as? HubAuthState.SignedIn)?.userId ?: return false
        val sp = context.applicationContext.getSharedPreferences("gd-chart-workspace-sync", Context.MODE_PRIVATE)
        fun base(key: String) = sp.getString(key, null)?.let { runCatching { json.parseToJsonElement(it) }.getOrNull() }
        val settingsKey = "base_$user"
        val drawingsKey = drawings?.let { "drawings_${user}_${it.account}_${it.symbol}" }
        // Someone else saved between the read and the write: read theirs and try again.
        repeat(3) {
            val remote = try {
                parseEnvelope(hub.client.send(PATH, "GET"))
            } catch (e: CancellationException) { throw e } catch (_: Exception) { return false }
            val before = captureLocal(prefs)
            var merged = ChartWorkspaceMerge.merge(base(settingsKey) as? JsonObject, encode(before), remote.rawWorkspace)
            val saved = remote.rawWorkspace["drawings"] as? JsonObject ?: JsonObject(emptyMap())
            val mine = drawings?.let { runCatching { it.list() }.getOrNull() }
            val market = drawings?.let { ChartWorkspaceMerge.marketKey(it.symbol) }.orEmpty()
            val lines = mine?.let {
                ChartWorkspaceMerge.mergeDrawings(base(drawingsKey!!) as? JsonArray, it, (saved[market] as? JsonArray).orEmpty(), drawings.symbol)
            }
            if (lines != null && lines.saved != (saved[market] as? JsonArray).orEmpty().toList()) {
                merged = JsonObject(merged + ("drawings" to JsonObject(saved + (market to JsonArray(lines.saved)))))
            }
            if (merged != remote.rawWorkspace) {
                val body = buildJsonObject {
                    put("base_version", remote.version)
                    put("workspace", merged)
                }
                try {
                    hub.client.send(PATH, "PUT", body)
                } catch (e: CancellationException) { throw e } catch (e: Exception) {
                    if (e is HubError && e.code == 409) return@repeat
                    return false
                }
            }
            // Saved. A setting changed here while it was on the way is this phone's newer one: next time.
            var changed = false
            if (captureLocal(prefs) == before) {
                runCatching { json.decodeFromJsonElement(ChartWorkspacePayload.serializer(), merged) }.getOrNull()?.let { applyToLocal(prefs, it) }
                val after = captureLocal(prefs)
                changed = after != before
                sp.edit().putString(settingsKey, encode(after).toString()).apply()
            }
            if (drawings != null && lines != null && mine != null) {
                for (d in lines.put) drawings.put(d)
                for (id in lines.delete) drawings.delete(id)
                val now = mine.associateBy { it.id } + lines.put.associateBy { it.id } - lines.delete.toSet()
                sp.edit().putString(drawingsKey, JsonArray(now.values.map { ChartWorkspaceMerge.encode(it) }).toString()).apply()
                changed = changed || lines.put.isNotEmpty() || lines.delete.isNotEmpty()
            }
            return changed
        }
        false
    }

    private const val PATH = "/v1/me/chart-workspace"
}
