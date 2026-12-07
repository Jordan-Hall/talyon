package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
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
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.DrawingShare
import com.golddesk.mobile.chart.SharedLayer
import com.golddesk.mobile.hub.ChartVisibility
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubChart
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.MarkupShapes
import com.golddesk.mobile.hub.SharedCharts
import com.golddesk.mobile.hub.SharedDrawings
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/*
 * Shared chart markup on the chart screen: a provider shares their chart and
 * can go live; a follower sees shared charts as an overlay they can show or
 * hide, and can copy one onto their own chart. Only lines, zones and labels
 * are shared, never trades, orders or profit.
 */

/** Shared charts for the signed-in hub user, or null with no hub or nobody signed in. */
@Composable
fun rememberSharedCharts(): SharedCharts? {
    val context = LocalContext.current
    val changes by HubRuntime.changes.collectAsState()
    val hub = remember(changes) { HubRuntime.session(context) } ?: return null
    val auth by hub.auth.state.collectAsState()
    return if (auth is HubAuthState.SignedIn) hub.charts else null
}

/** A failed sharing action, in words. */
internal fun sharingError(e: Throwable): String = when {
    e is HubError && e.code == 429 -> "That was a lot of chart changes in one minute. Wait a minute and try again."
    e is HubError && e.code == 404 -> "That chart is no longer shared with you."
    else -> HubWords.error(e, BuildConfig.BRAND_NAME)
}

private fun visibilityWords(v: ChartVisibility): String = when (v) {
    ChartVisibility.Followers -> "your followers"
    ChartVisibility.Brand -> "everyone at ${BuildConfig.BRAND_NAME}"
    ChartVisibility.Private -> "only you"
}

/** Whether the editor offers the share switch for [d], or says it stays on the phone. Null when my chart is not shared. */
fun drawingShare(charts: SharedCharts?, d: Drawing): DrawingShare? {
    if (charts == null || charts.myChart(d.symbol) == null) return null
    return if (MarkupShapes.shareable(d.kind)) DrawingShare.Choosable else DrawingShare.PhoneOnly
}

/**
 * Keeps the chart's shared layers current: reads what the brand allows, the
 * charts for the market on screen, and draws others' lines as they change.
 * Background reads fail quietly; the chart works the same without them.
 */
@Composable
fun SharedChartEffects(charts: SharedCharts?, model: ChartModel, onInfo: (String) -> Unit) {
    if (charts == null) {
        LaunchedEffect(model) { model.shared = emptyList() }
        return
    }
    val gate by charts.gate.collectAsState()
    LaunchedEffect(charts) { charts.refreshMe() }
    LaunchedEffect(charts, model.symbol, gate.anything) {
        if (!gate.anything) return@LaunchedEffect
        try {
            charts.watch(model.symbol)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Offline or refused: the next stream greeting reads it again,
            // and the sharing sheet says what went wrong when opened.
        }
    }
    LaunchedEffect(charts, model.symbol) {
        val symbol = model.symbol
        combine(charts.views, charts.hidden, charts.gate) { _, _, _ -> charts.layers(symbol) }.collect { views ->
            model.shared = views.map { v ->
                SharedLayer(
                    chartId = v.chart.id,
                    owner = v.chart.owner.name.ifBlank { "Someone" },
                    copied = v.copying,
                    drawings = v.drawings.mapNotNull { SharedDrawings.incoming(it, symbol) },
                )
            }
            model.touch()
        }
    }
    LaunchedEffect(charts) { charts.notices.collect { onInfo(it) } }
}

/**
 * The sharing sheet for the chart on screen. [onAdopt] receives lines that
 * were someone else's and are now mine (a copy kept when it is detached), for
 * the chart to add and save.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChartSharingSheet(
    charts: SharedCharts,
    model: ChartModel,
    marketLabel: String,
    onAdopt: (List<Drawing>) -> Unit,
    onDismiss: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val gate by charts.gate.collectAsState()
    val views by charts.views.collectAsState()
    val listed by charts.listed.collectAsState()
    val hidden by charts.hidden.collectAsState()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var people by remember { mutableStateOf(false) }
    var confirmStop by remember { mutableStateOf<HubChart?>(null) }
    val symbol = model.symbol
    val mine = remember(views, listed, symbol) { charts.myChart(symbol) }

    fun act(block: suspend () -> Unit) {
        if (busy) return
        busy = true; error = null
        scope.launch {
            try {
                block()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = sharingError(e)
            } finally {
                busy = false
            }
        }
    }

    LaunchedEffect(charts, symbol) {
        try {
            charts.refreshMe()
            charts.watch(symbol)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = sharingError(e)
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text("Shared charts", style = MaterialTheme.typography.titleLarge)
            Hint("Only lines, zones and labels are shared. Your trades, orders and profit never are.")
            error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }

            if (gate.canShare) {
                SectionTitle("Your $marketLabel chart")
                if (mine == null) {
                    ShareNew(model, gate.canGoLive, busy) { visibility, live ->
                        act {
                            val kept = charts.share(symbol, model.timeframe, visibility, live, model.drawings.filter { it.symbol == symbol })
                            onInfo(
                                "Your $marketLabel chart is shared with ${visibilityWords(visibility)}." +
                                    if (kept > 0) " $kept drawing${if (kept == 1) "" else "s"} stay on your phone." else "",
                            )
                        }
                    }
                } else {
                    SharedMine(mine, gate.canGoLive, busy,
                        onVisibility = { v -> act { charts.setVisibility(mine.id, v, mine.version); onInfo("Your $marketLabel chart is now shared with ${visibilityWords(v)}.") } },
                        onLive = { on -> act { charts.setLive(mine.id, on, mine.version); onInfo(if (on) "Your chart is live. Viewers see each change as you make it." else "Your chart is no longer live.") } },
                        onStop = { confirmStop = mine },
                    )
                }
            } else if (mine != null) {
                SectionTitle("Your $marketLabel chart")
                Hint("${BuildConfig.BRAND_NAME} has turned chart sharing off, so nobody else sees this chart now.")
                ActionButton("Delete my shared chart…", Modifier.fillMaxWidth(), enabled = !busy, danger = true, tag = "delete-shared-chart") { confirmStop = mine }
            }

            if (gate.seesShared) {
                SectionTitle("Shared with you")
                val byId = LinkedHashMap<Long, HubChart>()
                for (c in listed) if (SharedDrawings.sameSymbol(c.symbol, symbol) && !c.mine && !(views[c.id]?.mine ?: false)) byId[c.id] = c
                for (v in views.values) if (v.copying && !v.mine && SharedDrawings.sameSymbol(v.chart.symbol, symbol) && v.chart.id !in byId) byId[v.chart.id] = v.chart
                if (byId.isEmpty()) Hint("Nobody shares a $marketLabel chart with you right now. Follow people who share charts to see theirs here.")
                for (c in byId.values) {
                    val view = views[c.id]
                    val copying = view?.copying ?: c.copying
                    val lines = view?.drawings?.size ?: c.drawingCount
                    OthersChart(
                        chart = c, lines = lines, copying = copying, shown = copying || c.id !in hidden,
                        canCopy = gate.canCopy && view != null && view.version > 0, busy = busy,
                        onShown = { on -> charts.setHidden(c.id, hide = !on) },
                        onCopy = { act { charts.copy(c.id, requireNotNull(view) { "Refresh the chart detail before copying" }.version); onInfo("${ownerName(c)}'s lines are on your chart and follow their changes.") } },
                        onKeep = {
                            act {
                                val adopted = charts.stopCopying(c.id, keep = true)
                                onAdopt(adopted)
                                onInfo("${adopted.size} line${if (adopted.size == 1) " is" else "s are"} now yours to edit.")
                            }
                        },
                        onStopCopying = { act { charts.stopCopying(c.id, keep = false); onInfo("You stopped copying ${ownerName(c)}'s chart.") } },
                    )
                }
                TextButton(onClick = { people = true }, modifier = Modifier.heightIn(min = MinTap)) { Text("Find people to follow") }
            }
        }
    }

    confirmStop?.let { c ->
        DestructiveConfirmSheet(
            title = "Stop sharing this chart?",
            body = "Everyone who can see it, and anyone copying it, loses your lines. Your drawings stay on this phone.",
            confirm = "Stop sharing",
            onConfirm = {
                confirmStop = null
                act { charts.stopSharing(c.id, c.version); onInfo("Your $marketLabel chart is no longer shared.") }
            },
            onDismiss = { confirmStop = null },
        )
    }

    if (people) {
        val context = LocalContext.current
        HubRuntime.session(context)?.let { hub -> PeopleSheet(hub, onDismiss = { people = false }, onInfo = onInfo) }
    }
}

private fun ownerName(c: HubChart): String = c.owner.name.ifBlank { "Someone" }

@Composable
private fun VisibilityChoices(selected: ChartVisibility, enabled: Boolean, onPick: (ChartVisibility) -> Unit) {
    ChoiceTile("My followers", "People who follow you at ${BuildConfig.BRAND_NAME}.", selected == ChartVisibility.Followers, onClick = { if (enabled) onPick(ChartVisibility.Followers) })
    ChoiceTile("Everyone at ${BuildConfig.BRAND_NAME}", "Every member can see it.", selected == ChartVisibility.Brand, onClick = { if (enabled) onPick(ChartVisibility.Brand) })
    ChoiceTile("Only me", "Kept for you on the server. Nobody else sees it.", selected == ChartVisibility.Private, onClick = { if (enabled) onPick(ChartVisibility.Private) })
}

@Composable
private fun LiveRow(checked: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("Go live", style = MaterialTheme.typography.titleSmall)
            Text("People looking at your chart see each change as you make it.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, enabled = enabled, onCheckedChange = onChange)
    }
}

@Composable
private fun ShareNew(model: ChartModel, canGoLive: Boolean, busy: Boolean, onShare: (ChartVisibility, Boolean) -> Unit) {
    var visibility by remember { mutableStateOf(ChartVisibility.Followers) }
    var live by remember { mutableStateOf(false) }
    Hint("Share your lines on this chart. People you share with see them on their own chart.")
    VisibilityChoices(visibility, enabled = !busy) { visibility = it }
    if (canGoLive) LiveRow(live, enabled = !busy) { live = it }
    val phoneOnly = model.drawings.count { it.symbol == model.symbol && !MarkupShapes.shareable(it.kind) }
    if (phoneOnly > 0) {
        Hint("$phoneOnly drawing${if (phoneOnly == 1) "" else "s"} will stay on your phone. Fibs, channels, arrows, ellipses and vertical lines are not shared.")
    }
    Button(onClick = { onShare(visibility, live && canGoLive) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
        Text(if (busy) "Sharing…" else "Share this chart")
    }
}

@Composable
private fun SharedMine(
    mine: HubChart,
    canGoLive: Boolean,
    busy: Boolean,
    onVisibility: (ChartVisibility) -> Unit,
    onLive: (Boolean) -> Unit,
    onStop: () -> Unit,
) {
    val visibility = ChartVisibility.of(mine.visibility)
    Text(
        "● Shared with ${visibilityWords(visibility)}" + if (mine.live && canGoLive) " · live" else "",
        style = MaterialTheme.typography.bodyLarge,
    )
    Hint("New lines and changes are shared as you draw. Turn a line off in its settings to keep it to yourself.")
    VisibilityChoices(visibility, enabled = !busy) { if (it != visibility) onVisibility(it) }
    if (canGoLive) LiveRow(mine.live, enabled = !busy, onChange = onLive)
    else if (mine.live) Hint("Live charts are turned off for ${BuildConfig.BRAND_NAME}. People see your changes when they next open the chart.")
    ActionButton("Stop sharing this chart…", Modifier.fillMaxWidth(), enabled = !busy, danger = true, tag = "stop-sharing", onClick = onStop)
}

@Composable
private fun OthersChart(
    chart: HubChart,
    lines: Int,
    copying: Boolean,
    shown: Boolean,
    canCopy: Boolean,
    busy: Boolean,
    onShown: (Boolean) -> Unit,
    onCopy: () -> Unit,
    onKeep: () -> Unit,
    onStopCopying: () -> Unit,
) {
    Surface(
        Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(Radius.panel),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(ownerName(chart), style = MaterialTheme.typography.titleSmall)
                    Text(
                        listOf(
                            chart.timeframe,
                            "$lines line${if (lines == 1) "" else "s"}",
                            if (chart.live) "live now" else "",
                            if (copying) "copied onto your chart" else "",
                        ).filter { it.isNotBlank() }.joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (!copying) Switch(checked = shown, onCheckedChange = onShown)
            }
            if (!copying) Hint(if (shown) "Showing on your chart as dashed lines with ${ownerName(chart)}'s name." else "Hidden from your chart.")
            if (copying) {
                Hint("These lines stay on your chart and follow ${ownerName(chart)}'s changes. You cannot edit them unless you keep them as your own.")
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    OutlinedButton(onClick = onKeep, enabled = !busy, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Keep as my own") }
                    OutlinedButton(onClick = onStopCopying, enabled = !busy, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Stop copying") }
                }
            } else if (canCopy) {
                Button(onClick = onCopy, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Copy onto my chart") }
            }
        }
    }
}
