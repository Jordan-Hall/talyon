package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.chart.VolumePlacement
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.hub.ChartWorkspaceMerge
import com.golddesk.mobile.hub.ChartWorkspaceSync
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.SavedChart
import com.golddesk.mobile.hub.SavedViews
import com.golddesk.mobile.hub.SavedViewsStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

private fun shown(model: ChartModel) = SavedChart(
    symbol = model.symbol,
    timeframe = model.timeframe,
    lineChart = model.lineChart,
    scale = model.state.scaleMode,
    indicators = Indicator.serialise(model.indicators),
    subCharts = SubChart.serialise(model.subCharts),
    studies = model.activeRustStudies,
    volume = model.volumePlacement.name,
    pineScripts = com.golddesk.mobile.chart.PineChartBus.snapshotSynced(),
)

private fun show(chart: SavedChart, model: ChartModel, prefs: Prefs, onSymbolTimeframe: (String, String) -> Unit) {
    model.lineChart = chart.lineChart
    prefs.lineChart = chart.lineChart
    model.state.scaleMode = chart.scale
    prefs.indicators = chart.indicators
    model.indicators = Indicator.parse(chart.indicators)
    prefs.subCharts = chart.subCharts
    model.subCharts = SubChart.parse(chart.subCharts)
    prefs.rustStudies = chart.studies
    model.activeRustStudies = chart.studies
    chart.pineScripts?.let { com.golddesk.mobile.chart.PineChartBus.replaceAll(it, prefs) }
    val volume = VolumePlacement.entries.firstOrNull { it.name == chart.volume } ?: VolumePlacement.RIGHT
    model.volumePlacement = volume
    prefs.chartVolumePlacement = volume.name
    onSymbolTimeframe(chart.symbol, chart.timeframe)
    model.touch()
}

private enum class Ask { UPDATE, DELETE }

/**
 * The chart views this person saved, on any of their apps. [syncChart] sends and
 * reads the drawings of the market on screen; [onRestore] draws a signed-out
 * view's own lines again.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SavedViewsSheet(
    model: ChartModel,
    prefs: Prefs,
    syncChart: suspend () -> Unit,
    onSymbolTimeframe: (String, String) -> Unit,
    onRestore: (List<JsonObject>) -> Unit,
    onDismiss: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    val hub = remember { HubRuntime.session(context) }
    val auth = hub?.auth?.state?.collectAsState()?.value
    val member = (auth as? HubAuthState.SignedIn)?.userId
    val store = remember(hub, prefs) {
        SavedViewsStore(hub?.client, { (hub?.auth?.state?.value as? HubAuthState.SignedIn)?.userId }, { prefs.localChartViews }, { prefs.localChartViews = it })
    }
    var saved by remember { mutableStateOf<JsonObject?>(null) }
    var waiting by remember { mutableStateOf(0) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var name by remember { mutableStateOf("${model.symbol} ${model.timeframe}") }
    var filter by remember { mutableStateOf("") }
    var ask by remember { mutableStateOf<Pair<String, Ask>?>(null) }
    var tries by remember { mutableStateOf(0) }

    fun attempt(block: suspend () -> Unit) {
        busy = true
        error = null
        scope.launch {
            try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) { error = HubWords.error(e, brand) } finally { busy = false }
        }
    }

    LaunchedEffect(member, tries) {
        saved = null
        error = null
        waiting = if (member == null) 0 else SavedViews.list(store.local()).size
        try { saved = store.load() } catch (e: CancellationException) { throw e } catch (e: Exception) { error = HubWords.error(e, brand) }
    }

    fun keep(id: String?, title: String) = attempt {
        // The lines drawn a moment ago go with the view.
        if (store.signedIn) syncChart()
        val mine = model.drawings.filter { ChartWorkspaceMerge.marketKey(it.symbol) == ChartWorkspaceMerge.marketKey(model.symbol) }
        val done = store.edit { s ->
            val from = if (store.signedIn) s else JsonObject(s + ("drawings" to JsonObject(mapOf(
                ChartWorkspaceMerge.marketKey(model.symbol) to JsonArray(mine.map { ChartWorkspaceMerge.encode(it) }),
            ))))
            SavedViews.save(from, id, title, shown(model), System.currentTimeMillis())
        }
        if (done == null) {
            error = if (id == null) "You can keep ${SavedViews.MAX} views. Delete one to save another." else "That view has been deleted."
            runCatching { store.load() }.onSuccess { saved = it }
        } else {
            saved = done
            onInfo(if (id == null) "View saved" else "View updated")
        }
        ask = null
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 18.dp).padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("Saved views", style = MaterialTheme.typography.headlineSmall)
            Hint(
                if (member != null) "Your views open on any of your apps and the website."
                else "Saved on this phone. Sign in to $brand to open them on your other apps.",
            )
            if (waiting > 0) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (waiting == 1) "1 view was saved on this phone before you signed in." else "$waiting views were saved on this phone before you signed in.",
                    Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium,
                )
                FilledTonalButton(enabled = !busy, modifier = Modifier.heightIn(min = MinTap), onClick = {
                    attempt {
                        store.adopt()?.let { saved = it }
                        waiting = SavedViews.list(store.local()).size
                        if (waiting > 0) error = "You can keep ${SavedViews.MAX} views. Delete some to add the rest."
                        else onInfo("Views added to your account")
                    }
                }) { Text("Add them") }
            }
            error?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                if (saved == null) TextButton(onClick = { tries++ }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
            }
            val current = saved
            if (current == null) {
                if (error == null) Hint("Loading your views…")
                return@Column
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(name, { name = it.take(SavedViews.MAX_NAME) }, label = { Text("Save this chart as") }, singleLine = true, modifier = Modifier.weight(1f))
                Button(enabled = !busy && name.isNotBlank(), onClick = { keep(null, name) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Save view") }
            }
            val views = SavedViews.list(current)
            if (views.size > 6) OutlinedTextField(filter, { filter = it }, label = { Text("Find a view") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            if (views.isEmpty()) Hint("No views yet.")
            val active = SavedViews.active(current)
            val q = filter.trim()
            for (v in views.filter { q.isEmpty() || it.name.contains(q, true) || it.symbol.contains(q, true) }) {
                HorizontalDivider()
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(v.name, style = MaterialTheme.typography.titleMedium)
                        val scriptTag = when (v.scriptCount) {
                            0 -> ""
                            1 -> " · 1 script"
                            else -> " · ${v.scriptCount} scripts"
                        }
                        Hint("${v.symbol}, ${v.timeframe}$scriptTag" + if (v.id == active) " · Opened last" else "")
                    }
                    Button(enabled = !busy, modifier = Modifier.heightIn(min = MinTap), onClick = {
                        attempt {
                            // A line deleted here a moment ago must be gone everywhere before the view's own come back.
                            if (store.signedIn) syncChart()
                            val done = store.edit { SavedViews.open(it, v.id) }
                            val chart = done?.let { SavedViews.chart(it, v.id) }
                            if (chart == null) {
                                error = "That view has been deleted."
                                runCatching { store.load() }.onSuccess { saved = it }
                            } else {
                                show(chart, model, prefs, onSymbolTimeframe)
                                if (store.signedIn) ChartWorkspaceSync.onRemoteNotice() else onRestore(SavedViews.drawings(done, v.id))
                                onInfo("Opened ${v.name}")
                                onDismiss()
                            }
                        }
                    }) { Text("Open") }
                }
                val asked = ask?.takeIf { it.first == v.id }?.second
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (asked == null) {
                        TextButton(enabled = !busy, onClick = { ask = v.id to Ask.UPDATE }, modifier = Modifier.heightIn(min = MinTap)) { Text("Replace with this chart") }
                        TextButton(enabled = !busy, onClick = { ask = v.id to Ask.DELETE }, modifier = Modifier.heightIn(min = MinTap)) { Text("Delete") }
                    } else {
                        TextButton(enabled = !busy, modifier = Modifier.heightIn(min = MinTap), onClick = {
                            if (asked == Ask.UPDATE) keep(v.id, v.name) else attempt {
                                store.edit { SavedViews.delete(it, v.id) }?.let { saved = it }
                                ask = null
                                onInfo("View deleted")
                            }
                        }) { Text(if (asked == Ask.UPDATE) "Replace it" else "Delete it", color = MaterialTheme.colorScheme.error) }
                        TextButton(onClick = { ask = null }, modifier = Modifier.heightIn(min = MinTap)) { Text("Keep it") }
                    }
                }
            }
        }
    }
}
