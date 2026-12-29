package com.golddesk.mobile.ui

import com.golddesk.mobile.data.MobileAccount
import com.golddesk.mobile.data.ManagedTrade
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.IconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.collectAsState
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.FilterChip
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.VolumeOff
import androidx.compose.material.icons.filled.VolumeUp
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.ui.platform.testTag
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartBox
import com.golddesk.mobile.chart.ChartBoxStore
import com.golddesk.mobile.chart.ChartCanvas
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.TradeTags
import com.golddesk.mobile.chart.ChartPane
import com.golddesk.mobile.chart.SplitLayout
import com.golddesk.mobile.chart.CrosshairLink
import androidx.compose.runtime.snapshotFlow
import com.golddesk.mobile.chart.DrawingGeometry
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.DrawingEditor
import com.golddesk.mobile.chart.Overlay
import com.golddesk.mobile.chart.Pt
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.CoreLabel
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.TrendLine
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material3.ButtonDefaults
import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.indicatorLegend
import com.golddesk.mobile.chart.TradeLine
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.Sizing
import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.data.quickTradePlan
import androidx.compose.material3.Switch
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Edit
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.collectLatest
import com.golddesk.mobile.chart.historyLoads
import kotlinx.coroutines.launch
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import com.golddesk.mobile.chart.NativeChartStudies
import java.util.Locale
import kotlin.math.abs
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.sizeIn
import kotlinx.coroutines.delay
import com.golddesk.mobile.data.DefaultMarkets

val TIMEFRAMES = com.golddesk.mobile.chart.Timeframes.ALL
internal val TF_SECONDS = com.golddesk.mobile.chart.Timeframes.SECONDS

/** Chart + drawing tools + auto markup + one-tap trading. */
@OptIn(ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun ChartScreen(
    session: CoreSession,
    prefs: Prefs,
    contentPadding: PaddingValues,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    /** Landscape: the chart alone, edge to edge, with no strip or action bar. */
    fullScreen: Boolean = false,
    /** Where "Connect an MT5 account" goes while no account answers. */
    onConnect: () -> Unit = {},
    /** Opens the app's menu from the chart's toolbar. */
    onMenu: (() -> Unit)? = null,
    /** Where the assistant sends positions, history, an alert or a rule; null leaves the chart without the assistant. */
    assistantNav: AssistantNav? = null,
    /** Opens Pine Script Studio so users can add/edit custom Pine chart indicators & strategies. */
    onOpenPineStudio: ((com.golddesk.mobile.chart.ActivePineChartScript?) -> Unit)? = null,
    /** Opens the marketplace of shared scripts. */
    onOpenMarketplace: (() -> Unit)? = null,
    /** The app's less-used screens that belong with the chart, listed at the end of its ⋮ menu. */
    morePages: List<MenuAction> = emptyList(),
    /** The account in use, for the chip above the chart; it opens every account. */
    account: AccountWords.Chip? = null,
    onAccounts: () -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    // Reads the chart makes on its own (bars, news, the price watch) fail while
    // the account is not answering. That is said once, in the chart's empty
    // state and the desk strip, never as a raw socket error in a banner.
    val readError: (Throwable) -> Unit = { e -> if (session.connected) onError(e) }
    // Whether this pager page is on screen: a level being moved must not
    // follow you onto another tab.
    val shown = LocalPageShown.current
    // Shared chart markup from the brand's hub: null with no hub or nobody signed in.
    val sharedCharts = rememberSharedCharts()
    val shareGate = sharedCharts?.gate?.collectAsState()?.value
    // Read so the drawing editor's share switch follows my chart being shared or not.
    @Suppress("UNUSED_VARIABLE") val sharedViews = sharedCharts?.views?.collectAsState()?.value
    @Suppress("UNUSED_VARIABLE") val sharedListed = sharedCharts?.listed?.collectAsState()?.value
    var sharingOpen by remember { mutableStateOf(false) }
    var savedViewsOpen by remember { mutableStateOf(false) }
    var computerChat by remember { mutableStateOf<com.golddesk.mobile.hub.HubClient?>(null) }
    // A study whose settings the Studies sheet opens on: the gear in the chart's legend sets it.
    var studyTarget by remember { mutableStateOf<String?>(null) }
    val model = remember(session) {
        ChartModel(com.golddesk.mobile.chart.Timeframes.seconds(prefs.chartTimeframe)).also {
            it.symbol = prefs.chartSymbol; it.timeframe = prefs.chartTimeframe
            it.lineChart = prefs.lineChart
            it.overlays = prefs.overlays; it.indicators = Indicator.parse(prefs.indicators)
            it.levels = prefs.chartLevels
            it.studies = prefs.studySettings
            it.subCharts = SubChart.parse(prefs.subCharts)
            it.activeRustStudies = prefs.rustStudies
            it.studyValues = com.golddesk.mobile.chart.StudyValues.parse(prefs.chartStudyValues)
            it.state.subChartFraction = prefs.subChartFraction
            it.volumePlacement = com.golddesk.mobile.chart.VolumePlacement.entries
                .firstOrNull { vp -> vp.name.equals(prefs.chartVolumePlacement, ignoreCase = true) }
                ?: com.golddesk.mobile.chart.VolumePlacement.OFF
            it.volumeBox = ChartBoxStore.volume(prefs.chartVolumeBox)
            it.studyBoxes = ChartBoxStore.studies(prefs.chartStudyBoxes)
        }
    }
    val parts = remember(model) { ChartParts(model, prefs, onInfo) }
    // Settings may have changed them while another page was up.
    LaunchedEffect(parts, shown) { if (shown) parts.load() }
    // 2-way cloud sync for chart workspace (indicators, overlays, custom Pine charts, layouts, watchlists).
    val workspaceCtx = androidx.compose.ui.platform.LocalContext.current
    var compareSymbol by remember { mutableStateOf(prefs.chartCompare.ifBlank { null }) }
    // Kept here, off the list on screen: a symbol that has not loaded yet looks like one with no lines.
    var drawingsChanged by remember { mutableStateOf(0) }
    // Counted when a box is let go of, not while it moves.
    var boxesChanged by remember { mutableStateOf(0) }
    fun saveBox(id: String, box: ChartBox?) {
        if (id == ChartBoxStore.DOCKED_VOLUME) {
            prefs.chartVolumeBox = box?.let { ChartBoxStore.encode(it).toString() }.orEmpty()
            model.volumeBox = box
        } else {
            // Over what is saved now, which another device may have added to since the chart read it.
            prefs.chartStudyBoxes = ChartBoxStore.withStudy(prefs.chartStudyBoxes, id, box)
            model.studyBoxes = ChartBoxStore.studies(prefs.chartStudyBoxes)
        }
        boxesChanged++
        model.touch()
    }
    fun turnOffStudy(id: String) {
        when (id) {
            ChartBoxStore.DOCKED_VOLUME -> {
                model.volumePlacement = com.golddesk.mobile.chart.VolumePlacement.OFF
                prefs.chartVolumePlacement = "off"
                model.touch()
                return
            }
            // Switched off, not removed: the eye in the chart's list of scripts brings them back.
            ChartBoxStore.PINE -> com.golddesk.mobile.chart.PineChartBus.active.toList()
                .filter { it.enabled && !(it.overlay?.overlay ?: it.overlayFlag) }
                .forEach { com.golddesk.mobile.chart.PineChartBus.toggle(it.id, prefs) }
            else -> {
                model.subCharts.firstOrNull { it.kind == id }?.let { sub ->
                    model.subCharts = model.subCharts - sub
                    prefs.subCharts = SubChart.serialise(model.subCharts)
                }
                if (id in model.activeRustStudies) {
                    model.activeRustStudies = model.activeRustStudies - id
                    prefs.rustStudies = model.activeRustStudies
                }
            }
        }
        saveBox(id, null)
    }
    val syncAccount = com.golddesk.mobile.data.MyMarkets.accountKey(session.state?.login ?: 0L, session.state?.server.orEmpty())
    suspend fun syncWorkspace() {
        val symbol = model.symbol
        val drawings = if ((session.state?.login ?: 0L) == 0L) null else com.golddesk.mobile.hub.ChartWorkspaceSync.Drawings(
            account = syncAccount,
            symbol = symbol,
            list = { session.client.drawings(symbol).map { Drawing.fromCore(it) } },
            put = { session.client.putDrawing(it.toCore()) },
            delete = { session.client.deleteDrawing(it) },
        )
        val pulled = try {
            com.golddesk.mobile.hub.ChartWorkspaceSync.sync(workspaceCtx, prefs, drawings)
        } catch (e: CancellationException) { throw e } catch (_: Exception) { false }
        if (!pulled) return
        model.indicators = Indicator.parse(prefs.indicators)
        model.subCharts = SubChart.parse(prefs.subCharts)
        model.overlays = prefs.overlays
        model.studies = prefs.studySettings
        model.lineChart = prefs.lineChart
        model.activeRustStudies = prefs.rustStudies
        model.studyValues = com.golddesk.mobile.chart.StudyValues.parse(prefs.chartStudyValues)
        model.volumePlacement = com.golddesk.mobile.chart.VolumePlacement.entries
            .firstOrNull { it.name.equals(prefs.chartVolumePlacement, ignoreCase = true) } ?: com.golddesk.mobile.chart.VolumePlacement.OFF
        model.volumeBox = ChartBoxStore.volume(prefs.chartVolumeBox)
        model.studyBoxes = ChartBoxStore.studies(prefs.chartStudyBoxes)
        parts.load()
        compareSymbol = prefs.chartCompare.ifBlank { null }
        com.golddesk.mobile.chart.PineChartBus.hydrateFromPrefs(prefs, force = true)
        if (drawings != null && model.symbol == symbol) {
            runCatching { session.client.drawings(symbol) }.onSuccess { read ->
                if (model.symbol == symbol) model.drawings = read.map { Drawing.fromCore(it) }
            }
        }
        model.touch()
    }
    LaunchedEffect(Unit) { com.golddesk.mobile.chart.PineChartBus.hydrateFromPrefs(prefs) }
    LaunchedEffect(session, model.symbol, syncAccount) {
        syncWorkspace()
        com.golddesk.mobile.hub.ChartWorkspaceSync.changed.collect { syncWorkspace() }
    }
    val activePineScripts = com.golddesk.mobile.chart.PineChartBus.active.toList()
    val scriptShelf = com.golddesk.mobile.chart.PineChartBus.shelf.toList()
    var failedScripts by remember { mutableStateOf<Set<String>>(emptySet()) }
    LaunchedEffect(model.indicators, model.subCharts, model.overlays, model.studies, model.lineChart, activePineScripts,
        model.activeRustStudies, model.studyValues, model.volumePlacement, compareSymbol, drawingsChanged, boxesChanged, parts.changes, scriptShelf) {
        delay(2_500)
        syncWorkspace()
    }
    // Keep PineChartBus warm with the active chart's loaded candles so Script Studio never lacks bars.
    LaunchedEffect(model.symbol, model.timeframe, model.series.size) {
        val n = model.series.size
        if (n >= 2) {
            val cached = (0 until n).map { model.series.bar(it) }
            com.golddesk.mobile.chart.PineChartBus.updateChartContext(model.symbol, model.timeframe, cached)
        }
    }
    // Sync & auto-recompute enabled custom Pine chart scripts whenever symbol, timeframe, or bars change.
    LaunchedEffect(activePineScripts, model.symbol, model.timeframe, model.series.size, model.hidden) {
        val enabledScripts = activePineScripts.filter { it.enabled && !model.isHidden(com.golddesk.mobile.chart.ChartHidden.script(it.id)) }
        if (enabledScripts.isEmpty()) {
            if (model.pineOverlays.isNotEmpty()) {
                model.pineOverlays = emptyList()
                model.touch()
            }
            return@LaunchedEffect
        }
        val sz = model.series.size
        if (sz < 2) {
            model.pineOverlays = enabledScripts.mapNotNull { it.overlay }
            model.touch()
            return@LaunchedEffect
        }
        val failed = mutableSetOf<String>()
        val recomputed = withContext(Dispatchers.Default) {
            val barsJson = kotlinx.serialization.json.buildJsonArray {
                for (i in 0 until sz) {
                    add(kotlinx.serialization.json.buildJsonObject {
                        put("time", kotlinx.serialization.json.JsonPrimitive(model.series.times[i]))
                        put("open", kotlinx.serialization.json.JsonPrimitive(model.series.opens[i]))
                        put("high", kotlinx.serialization.json.JsonPrimitive(model.series.highs[i]))
                        put("low", kotlinx.serialization.json.JsonPrimitive(model.series.lows[i]))
                        put("close", kotlinx.serialization.json.JsonPrimitive(model.series.closes[i]))
                        put("volume", kotlinx.serialization.json.JsonPrimitive(model.series.volumes[i]))
                    })
                }
            }
            enabledScripts.mapNotNull { item ->
                runCatching {
                    val inputsEl = runCatching {
                        kotlinx.serialization.json.Json.parseToJsonElement(item.inputsJson)
                    }.getOrElse { kotlinx.serialization.json.buildJsonObject {} }
                    val req = kotlinx.serialization.json.buildJsonObject {
                        put("source", kotlinx.serialization.json.JsonPrimitive(item.source))
                        put("symbol", kotlinx.serialization.json.JsonPrimitive(model.symbol))
                        put("tf", kotlinx.serialization.json.JsonPrimitive(model.timeframe))
                        put("bars", barsJson)
                        put("inputs", inputsEl)
                    }.toString()
                    val raw = if (com.golddesk.mobile.engine.EngineNative.available()) {
                        com.golddesk.mobile.engine.EngineNative.pineRun(req)
                    } else {
                        session.client.pineRun(req)
                    }
                    com.golddesk.mobile.chart.PineChartOverlay.parseFromRunOutputJson(raw)
                }.getOrNull().also { if (it == null) failed += item.id } ?: item.overlay
            }
        }
        model.pineOverlays = recomputed
        failedScripts = failed
        model.touch()
    }
    // Multi-timeframe HTF overlay (Off / H1 / H4) rendered right on this chart.
    var htfTf by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(session, model.symbol, htfTf) {
        val tf = htfTf
        if (tf == null) { model.htfOverlay = null; model.touch(); return@LaunchedEffect }
        while (true) {
            runCatching { com.golddesk.mobile.data.ChartBars.load(session.client, model.symbol, tf, 160) }
                .onSuccess { htfBars ->
                    model.htfOverlay = com.golddesk.mobile.chart.HtfOverlayCalculator.compute(tf, htfBars)
                    model.touch()
                }
            com.golddesk.mobile.engine.visibleDelay(60_000)
        }
    }
    // Another market laid over this one, on the same candle length.
    var compareFailed by remember { mutableStateOf(false) }
    LaunchedEffect(session, model.symbol, model.timeframe, compareSymbol) {
        model.compare = null
        compareFailed = false
        model.state.autoscale()
        model.touch()
        val other = compareSymbol?.takeIf { it != model.symbol } ?: return@LaunchedEffect
        val tf = model.timeframe
        while (true) {
            val bars = try {
                com.golddesk.mobile.data.ChartBars.load(session.client, other, tf, model.series.size.coerceIn(500, 1000))
            } catch (e: CancellationException) { throw e } catch (_: Exception) { emptyList() }
            if (bars.isNotEmpty()) {
                model.compare = com.golddesk.mobile.chart.CompareOverlay(other, bars)
                model.touch()
            }
            compareFailed = model.compare == null
            com.golddesk.mobile.engine.visibleDelay(30_000)
        }
    }
    // Interactive Bar Replay Practice playback ticker + synced HTF bars (zero look-ahead)
    LaunchedEffect(model.replaySession.active, model.replaySession.playing, model.replaySession.speed) {
        while (model.replaySession.active && model.replaySession.playing && !model.replaySession.atEnd) {
            delay(model.replaySession.intervalMs)
            val next = model.replaySession.stepForward()
            model.replaySession = next
            model.setBars(next.visibleBars)
        }
    }
    LaunchedEffect(model.replaySession.active, model.replaySession.cursor, session.connected) {
        if (!model.replaySession.active || !session.connected) {
            model.syncedReplayHtfBars = emptyList()
            return@LaunchedEffect
        }
        val curTime = model.replaySession.currentBar?.time ?: return@LaunchedEffect
        val htfSec = if (model.series.tfSeconds < 3600L) 3600L else 14400L
        runCatching { session.client.replaySyncedHtf(model.replaySession.bars, curTime, htfSec) }
            .onSuccess { model.syncedReplayHtfBars = it }
    }
    // Fetch Rust `gd-studies` bundle & TPO/CVD profile whenever toggled or series updates
    // Never another market's values under this one's candles.
    LaunchedEffect(model.symbol, model.timeframe) {
        model.rustStudies = emptyList(); model.failedStudies = emptySet(); model.chartProfile = null
    }
    LaunchedEffect(session.connected) {
        if (session.connected && model.studyCatalogue.isEmpty()) runCatching { session.client.studyCatalogue() }.onSuccess { model.studyCatalogue = it }
    }
    LaunchedEffect(model.symbol, model.timeframe, model.series.version, model.activeRustStudies, model.subCharts, model.studyValues, model.studyCatalogue, session.connected) {
        if (!session.connected || model.series.size < 5) return@LaunchedEffect
        val keys = com.golddesk.mobile.chart.StudyDrawing.keys(model.activeRustStudies, model.subCharts)
        val bars = (0 until model.series.size).map { model.series.bar(it) }
        if (keys.isNotEmpty()) {
            try {
                val answer = session.client.chartStudies(bars, com.golddesk.mobile.chart.StudyValues.specs(keys, model.subCharts, model.studyCatalogue, model.studyValues))
                model.rustStudies = answer.studies
                model.failedStudies = com.golddesk.mobile.chart.StudyDrawing.failed(keys, answer)
            } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) {
                model.rustStudies = emptyList(); model.failedStudies = keys.toSet()
            }
            model.touch()
        } else if (model.rustStudies.isNotEmpty() || model.failedStudies.isNotEmpty()) {
            model.rustStudies = emptyList(); model.failedStudies = emptySet(); model.touch()
        }
        val wantTpo = "tpo" in model.activeRustStudies
        if (wantTpo) {
            runCatching { session.client.chartProfile(bars, includeTpo = true, includeCvd = false) }
                .onSuccess { model.chartProfile = it; model.touch() }
        } else if (model.chartProfile != null) {
            model.chartProfile = null; model.touch()
        }
    }
    var bracketBusy by remember { mutableStateOf(false) }
    var dismissedRadarKey by remember { mutableStateOf<String?>(null) }
    var domLadderOpen by remember { mutableStateOf(false) }
    var keepScreenOn by remember { mutableStateOf(false) }
    // Keep screen awake while monitoring active charts when enabled.
    androidx.compose.runtime.DisposableEffect(workspaceCtx, keepScreenOn, shown) {
        val window = (workspaceCtx as? android.app.Activity)?.window
        if (keepScreenOn && shown) window?.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window?.clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
    // The member's price alerts on this market, as lines: long-press a price
    // and "Add alert here" to add one, drag a line to move its alert.
    val appContext = androidx.compose.ui.platform.LocalContext.current.applicationContext
    fun alertHub() = com.golddesk.mobile.hub.HubRuntime.session(appContext)?.takeIf { it.auth.signedIn }?.client
    suspend fun refreshAlertLines() {
        val symbol = model.symbol
        val list = runCatching { com.golddesk.mobile.data.PriceAlertSync.pull(alertHub(), session.client) }.getOrNull() ?: return
        if (model.symbol != symbol) return
        model.alertLines = list.alerts
            .filter { com.golddesk.mobile.data.PriceAlertWords.sameMarket(it.symbol, symbol) && it.level != null && (it.status == "watching" || it.status == "paused") }
            .map { com.golddesk.mobile.chart.AlertLine(it.id, it.level!!, it.status == "paused") }
    }
    LaunchedEffect(session, model.symbol) {
        while (true) { refreshAlertLines(); com.golddesk.mobile.engine.visibleDelay(15_000) }
    }
    fun saveAlert(id: String?, draft: com.golddesk.mobile.data.AlertDraft, done: String) {
        scope.launch {
            runCatching { com.golddesk.mobile.data.PriceAlertSync.save(alertHub(), session.client, id, draft) }
                .onSuccess { onInfo(done); refreshAlertLines() }
                .onFailure { onError(it) }
        }
    }
    SharedChartEffects(sharedCharts, model, onInfo)
    // Order flow (docs/ORDERFLOW.md): Bitcoin while the brand has it on; gold from
    // the member's own COMEX data (docs/ORDERFLOW_GOLD.md) or the brand's licensed
    // feed. Only while you have chosen to show it and this chart shows it.
    val orderFlow = com.golddesk.mobile.orderflow.rememberOrderFlowChart(model, shareGate?.bitcoinOrderFlow == true, shareGate?.switches?.orderflowGoldHub == true)
    var ladderPick by remember { mutableStateOf<Long?>(null) }
    var orderFlowSettingsOpen by remember { mutableStateOf(false) }
    var footprintOpen by remember { mutableStateOf(false) }
    var lineMenu by remember { mutableStateOf<TradeLine?>(null) }
    /** A trade tag's x was tapped: asks before closing the position or cancelling the order. */
    var tagCloseAsk by remember { mutableStateOf<TradeLine?>(null) }
    var tradesExpanded by remember { mutableStateOf(false) }
    // Top (under the toolbar, MT5-style) unless the owner chose Bottom (above the tabs), On the chart or Hidden.
    val showOrderBar = parts.barPlace != "hidden"
    val orderBarPosition = parts.barPlace
    val groupActions = remember(session) { GroupActions(session, onInfo, onError) }
    var sheetOpen by remember { mutableStateOf(false) }
    var tradeDefaults by remember(model.symbol) { mutableStateOf(prefs.quickTrade(model.symbol)) }
    var showTradeSettings by remember { mutableStateOf(false) }
    var infoOpen by remember { mutableStateOf(false) }
    var readOpen by remember { mutableStateOf(false) }
    var localAiOpen by remember { mutableStateOf(false) }
    var localAiPrompt by remember { mutableStateOf<String?>(null) }
    var localAiSpoken by remember { mutableStateOf(false) }
    var chartVoicePartial by remember { mutableStateOf("") }
    val chartMic = rememberOnDeviceMic(
        onPartial = { chartVoicePartial = it },
        onFinal = { said ->
            chartVoicePartial = ""
            localAiPrompt = said.take(300)
            localAiSpoken = true
            localAiOpen = true
        },
        onProblem = { msg ->
            chartVoicePartial = ""
            onInfo(msg)
        },
    )
    val oneClick = parts.oneClick
    var attachProtection by remember { mutableStateOf(prefs.quickTradeProtection) }
    var quickChangeUnread by remember { mutableStateOf(prefs.quickTradeChangeUnread) }
    val stopRule = rememberStopRule(session, model.symbol)
    var loading by remember { mutableStateOf(false) }
    // The drawn layer -- your lines and the auto-charting -- still arriving
    // while the price is already on screen. Never blocks the chart.
    var overlaysLoading by remember { mutableStateOf(false) }
    var toolsTab by remember { mutableStateOf<String?>(null) }
    var drawingEditorId by remember { mutableStateOf<String?>(null) }
    // Where the quick panel is open, if it is: the tap that raised it.
    var wheelAt by remember { mutableStateOf<androidx.compose.ui.geometry.Offset?>(null) }
    var ticket by remember { mutableStateOf<TicketPrefill?>(null) }
    var loadingOlder by remember { mutableStateOf(false) }
    // The quick panel is a transient thing: the moment anything else opens — a
    // sheet, the ticket, the drawing tools — it should get out of the way rather
    // than sit there behind it.
    LaunchedEffect(sheetOpen, toolsTab, ticket) {
        if (sheetOpen || toolsTab != null || ticket != null) wheelAt = null
    }
    var oldest by remember { mutableStateOf<Long?>(null) }
    // The timeframe picker and the member's pinned timeframes.
    var tfPickerOpen by remember { mutableStateOf(false) }
    var favouriteTfs by remember { mutableStateOf(prefs.chartFavouriteTimeframes) }
    var customTfs by remember { mutableStateOf(prefs.chartCustomTimeframes) }
    // What this desk trades, not everything the broker lists. The web terminal
    // returns all 1230 of Vantage's symbols, which made the picker a scroll
    // through every equity on the exchange; the engine's configured symbols are
    // the ones that have prices, rules and a spec here.
    var tradable by remember(session) { mutableStateOf<List<String>>(emptyList()) }
    LaunchedEffect(session) {
        runCatching { session.client.settings() }.onSuccess { tradable = it.symbols }
    }
    // A brand limited to a few markets offers those, whatever the broker
    // calls them, and nothing else.
    val markets = rememberMarkets(session)
    val defaultSymbols = if (markets.restricted) markets.choosable.ifEmpty { listOf(model.symbol) }
        else (tradable.takeIf { it.isNotEmpty() }
            ?: session.state?.specs?.keys?.sorted()?.takeIf { it.size <= 25 }
            ?: DefaultMarkets.LIST)
            // The index CFDs the broker lists, to choose; never added to the watched markets.
            .plus(com.golddesk.mobile.data.BrandSymbols.indices(session.state?.specs?.keys.orEmpty(), emptyList()).values).distinct()
    // The member's own list on top: markets added from the broker's full list,
    // defaults removed; kept per MT5 account (MyMarkets).
    val marketAccount = com.golddesk.mobile.data.MyMarkets.accountKey(session.state?.login ?: 0L, session.state?.server.orEmpty())
    var marketEdits by remember(marketAccount) { mutableStateOf(prefs.chartMarketEdits(marketAccount)) }
    fun saveMarketEdits(next: com.golddesk.mobile.data.MyMarkets.Edits) { marketEdits = next; prefs.setChartMarketEdits(marketAccount, next) }
    LaunchedEffect(marketAccount, session.state?.positions, session.state?.orders, defaultSymbols) {
        if (marketAccount == "none") return@LaunchedEffect
        val updated = com.golddesk.mobile.data.MarketCatalog.autoAddTraded(
            marketEdits, defaultSymbols, session.state?.positions.orEmpty(), session.state?.orders.orEmpty(),
        )
        if (updated != null) saveMarketEdits(updated)
    }
    val symbols = com.golddesk.mobile.data.MyMarkets.list(defaultSymbols, marketEdits)
        .filter { !markets.restricted || markets.allows(it) }.ifEmpty { listOf(model.symbol) }
    var addMarketOpen by remember { mutableStateOf(false) }
    var editMarketsOpen by remember { mutableStateOf(false) }
    // Read when a market is about to be removed: a strategy that is on keeps it.
    var marketSettings by remember(session) { mutableStateOf<com.golddesk.mobile.data.CoreSettings?>(null) }
    LaunchedEffect(session, editMarketsOpen) { if (editMarketsOpen) runCatching { session.client.settings() }.onSuccess { marketSettings = it } }
    // Another account may have another name for the same market: the chart follows the account in use.
    LaunchedEffect(session, session.state?.specs?.keys, model.symbol) {
        val names = session.state?.specs?.keys?.takeIf { it.isNotEmpty() } ?: return@LaunchedEffect
        if (model.symbol !in names) com.golddesk.mobile.paper.PaperSymbols.match(model.symbol, names)?.let { model.symbol = it }
    }
    // A chart saved on a market this build does not show, or under another
    // broker's name, opens on the first one it does.
    LaunchedEffect(markets) {
        if (markets.symbols.isNotEmpty() && !markets.allows(model.symbol)) model.symbol = markets.symbols.first()
    }

    // Two or three charts at once, e.g. gold over the dollar index. The
    // trading pane is this screen's own chart, so the order bar, the ticket
    // and the tools need no idea of panes; the others only watch. Tapping one
    // swaps its market and timeframe into the trading chart, in place.
    var split by remember(session) {
        val here = ChartPane(model.symbol, model.timeframe)
        mutableStateOf(SplitLayout.parse(prefs.chartSplit, here).let { it.withPane(it.focus, here) })
    }
    // The range moves with each finished 15-minute candle, and is only asked for while it is shown.
    LaunchedEffect(model.symbol, model.shows(com.golddesk.mobile.chart.ChartShown.RANGE), model.nowMs / 900_000L, session.connected) {
        model.ranges = emptyList()
        if (model.shows(com.golddesk.mobile.chart.ChartShown.RANGE) && session.connected && session.paper == null)
            model.ranges = session.client.priceRange(model.symbol)?.takeIf { it.on }?.ranges.orEmpty()
        model.touch()
    }
    LaunchedEffect(model.symbol, model.timeframe) { split = split.withPane(split.focus, ChartPane(model.symbol, model.timeframe)) }
    LaunchedEffect(markets) { if (markets.restricted) split = split.limitedTo(markets.symbols) }
    LaunchedEffect(split) { prefs.chartSplit = split.encode() }
    // One moment across the stacked panes: whichever pane holds a crosshair
    // publishes the time under it, and every other pane marks that time.
    var link by remember(session) { mutableStateOf<Pair<Int, Long>?>(null) }
    LaunchedEffect(model, split.focus, split.panes.size) {
        if (split.panes.size < 2) { link = null; model.linkedTime = null; return@LaunchedEffect }
        snapshotFlow { model.crosshair?.let { CrosshairLink.timeAt(model, it.first) } }.collect { t ->
            val me = split.focus
            link = if (t != null) me to t else link?.takeIf { it.first != me }
        }
    }
    LaunchedEffect(model, link, split.focus) { model.linkedTime = link?.takeIf { it.first != split.focus }?.second; model.touch() }

    fun focusPane(index: Int) {
        if (index == split.focus) return
        link = null
        split = split.focusOn(index)
        model.symbol = split.focused.symbol; model.timeframe = split.focused.timeframe
    }

    // News markers: always show news on the chart immediately whenever enabled in chart settings,
    // OR whenever a news blackout / non-negotiable news rule is active on the engine.
    var newsTrigger by remember { mutableStateOf(0) }
    LaunchedEffect(session, model.symbol, newsTrigger) {
        while (true) {
            val ruleBook = runCatching { session.client.rulebook() }.getOrNull()
            val ruleNewsImp = ruleBook?.rules?.mapNotNull { com.golddesk.mobile.data.RulePresets.newsImportanceForRule(it.rule) }
                ?.let { list -> if ("low" in list) "low" else list.firstOrNull() }
            val blackoutOn = runCatching { session.client.protections().newsBlackoutEnabled }.getOrDefault(false)
            val showNews = prefs.newsOnChart || blackoutOn || ruleNewsImp != null
            if (showNews) {
                val minImp = when {
                    ruleNewsImp == "low" || prefs.newsMinImportance == "low" -> "low"
                    prefs.newsMinImportance == "medium" -> "medium"
                    else -> "high"
                }
                // A failed read keeps the markers already drawn rather than
                // wiping them; the News screen says why in words.
                runCatching { session.client.calendar() }.onSuccess { cal ->
                    if (cal.ok) {
                        model.news = com.golddesk.mobile.data.NewsFilter.forChart(cal.events, model.symbol, minImp)
                        model.touch()
                    }
                }.onFailure(readError)
            } else {
                model.news = emptyList()
                model.touch()
            }
            delay(60_000)
        }
    }

    suspend fun loadMarkup() {
        val symbol = model.symbol; val timeframe = model.timeframe
        val result = runCatching { session.client.markup(symbol, timeframe, 500) }
        currentCoroutineContext().ensureActive()
        if (model.symbol == symbol && model.timeframe == timeframe) result.onSuccess { model.markup = it }
    }

    suspend fun loadOverlays(symbol: String, timeframe: String) = coroutineScope {
        // Both belong to this effect's scope, so changing symbol or timeframe
        // cancels them rather than letting a stale overlay land on a new chart.
        overlaysLoading = true
        val drawn = launch {
            val result = runCatching { session.client.drawings(symbol) }
            val drawings = result.getOrDefault(emptyList())
            currentCoroutineContext().ensureActive()
            if (model.symbol == symbol && model.timeframe == timeframe) {
                model.drawings = drawings.map { Drawing.fromCore(it) }
                // Only a real read: an empty list from a failed one is not "no lines".
                if (result.isSuccess) sharedCharts?.let { shared ->
                    val mine = model.drawings
                    scope.launch { runCatching { shared.syncMine(symbol, mine) } }
                }
            }
        }
        val marked = launch { loadMarkup() }
        try {
            drawn.join(); marked.join()
        } finally {
            overlaysLoading = false
        }
    }

    // Price first. The candles and the live trades are the chart; your lines
    // and the auto-charting are a layer on top of it. Fetching all three before
    // drawing anything meant a blank screen for as long as the slowest one
    // took, so the bars release the screen and the drawn layer catches up.
    // The history is asked for again when the broker link comes up: right
    // after the engine starts, a market it does not hold yet cannot load (see
    // historyLoads), and asking once left this pane with only the live bars.
    suspend fun loadAll() {
        val symbol = model.symbol; val timeframe = model.timeframe
        loading = true
        try {
            historyLoads(snapshotFlow { session.brokerReady }, want = 500,
                fetch = { com.golddesk.mobile.data.ChartBars.load(session.client, symbol, timeframe, 500) },
                onError = { loading = false; readError(it) },
            ).collectLatest { bars ->
                if (model.symbol != symbol || model.timeframe != timeframe) return@collectLatest
                loading = false
                model.resetSeries(com.golddesk.mobile.chart.Timeframes.seconds(timeframe), bars)
                oldest = bars.firstOrNull()?.time
                loadOverlays(symbol, timeframe)
            }
        } finally {
            loading = false
        }
    }

    LaunchedEffect(session, model.symbol, model.timeframe) {
        prefs.chartSymbol = model.symbol; prefs.chartTimeframe = model.timeframe
        model.selectedId = null; model.pendingPoints = emptyList()
        model.resetSeries(com.golddesk.mobile.chart.Timeframes.seconds(model.timeframe), emptyList())
        model.markup = null; model.drawings = emptyList()
        oldest = null; loadingOlder = false; wheelAt = null; ticket = null; lineMenu = null; drawingEditorId = null
        loadAll()
    }
    // One timer for the whole chart: it drives the bar countdown and the clock.
    LaunchedEffect(model) {
        while (true) {
            model.nowMs = System.currentTimeMillis()
            model.touch()
            // cheap place to persist a dragged divider without a callback
            if (prefs.subChartFraction != model.state.subChartFraction) prefs.subChartFraction = model.state.subChartFraction
            com.golddesk.mobile.engine.visibleDelay(1_000)
        }
    }
    // The phone streams only the prices in use; while this chart is open its
    // symbol is one of them. An older engine without /watch streams everything.
    LaunchedEffect(session, model.symbol) {
        while (true) {
            runCatching { session.client.watch(listOf(model.symbol)) }
            com.golddesk.mobile.engine.visibleDelay(30_000)
        }
    }
    LaunchedEffect(model, session.state, model.symbol) {
        val s = session.state ?: return@LaunchedEffect
        model.serverOffsetSeconds = s.serverUtcOffsetSeconds ?: 0L
        model.positions = s.positions; model.orders = s.orders
        model.accountCurrency = s.currency
        model.spec = s.specs[model.symbol] ?: com.golddesk.mobile.data.CoreSpec(tickValue = 0.0)
        model.touch()
    }
    // Alerts on your own lines: the price crossing one is the event, so we
    // compare the last price to this one and only fire on the change of side.
    val alertSide = remember(model, model.symbol) { mutableStateMapOf<String, Int>() }
    LaunchedEffect(model, model.symbol, session.quotes[model.symbol]) {
        val q = session.quotes[model.symbol]
        if (q == null) {
            model.bid = 0.0; model.ask = 0.0; model.quoteMs = 0L; model.touch()
            return@LaunchedEffect
        }
        model.bid = q.bid; model.ask = q.ask; model.quoteMs = q.timeMs; model.touch()
        val mid = (q.bid + q.ask) / 2
        for (d in model.drawings) {
            if (!d.alert || d.symbol != model.symbol) continue
            val level = DrawingGeometry.levelAt(d, q.timeMs / 1000) ?: continue
            val side = if (mid >= level) 1 else -1
            val was = alertSide.put(d.id, side)
            if (was != null && was != side) {
                onInfo("${markets.label(model.symbol)} crossed your ${d.kind.label.lowercase()} at ${String.format(Locale.UK, "%.${model.spec.digits}f", level)}")
            }
        }
    }
    LaunchedEffect(session, model.symbol, model.timeframe) {
        // A timeframe the engine stores arrives as it is; any other is built here
        // from its base timeframe's live bar, on the broker's clock, as gd-core builds its history.
        val base = com.golddesk.mobile.chart.Timeframes.base(model.timeframe)
        session.bars.collect { (sym, tf, bar) ->
            if (sym != model.symbol) return@collect
            if (tf == model.timeframe) model.upsertBar(bar)
            else if (tf == base && base != model.timeframe) model.mergeBaseBar(bar, com.golddesk.mobile.chart.Timeframes.frameStart(bar.time, model.timeframe, model.serverOffsetSeconds))
        }
    }
    LaunchedEffect(session, model.symbol, model.timeframe) {
        // A built timeframe has no markup event of its own: a base candle closing
        // is the cue, but only the one that also closes the built candle.
        val tf = model.timeframe
        val base = com.golddesk.mobile.chart.Timeframes.base(tf)
        fun openNow() = com.golddesk.mobile.chart.Timeframes.frameStart(System.currentTimeMillis() / 1000, tf, model.serverOffsetSeconds)
        var frameOpen = openNow()
        session.markupInvalidated.collect { (sym, t) ->
            if (sym != model.symbol) return@collect
            if (t == tf) loadMarkup()
            else if (t == base && base != tf) {
                val open = openNow()
                if (open != frameOpen) loadMarkup()
                frameOpen = open
            }
        }
    }

    @Suppress("UNUSED_VARIABLE") val chartRevision = model.version
    LaunchedEffect(model.series, model.series.version, model.indicators, model.subCharts, model.studies.oltg, model.studyValues) {
        val source = model.series
        val version = source.version
        val closes = source.closes.copyOf(source.size)
        val indicators = model.studyIndicators(); val panes = model.subCharts
        val lengths = com.golddesk.mobile.chart.StudyValues.macd(model.studyValues)
        val candles = if (indicators.any { it.kind == com.golddesk.mobile.chart.Indicator.VWAP }) NativeChartStudies.Candles(
            source.times.copyOf(source.size), source.highs.copyOf(source.size), source.lows.copyOf(source.size),
            source.volumes.copyOf(source.size), model.serverOffsetSeconds) else null
        try {
            val result = withContext(Dispatchers.Default) {
                NativeChartStudies.calculate(closes, version, indicators, panes, candles, lengths)
            }
            model.installStudies(source, version, result)
        } catch (t: Throwable) {
            if (t is CancellationException) throw t
            if (model.series === source && source.version == version) model.studyStatus = "Native studies unavailable"
        }
    }

    fun persist(d: Drawing) {
        scope.launch {
            runCatching { session.client.putDrawing(d.toCore()) }.onFailure(onError)
            drawingsChanged++
        }
        sharedCharts?.localChanged(d)
    }

    fun labelFor(d: Drawing, positive: Boolean) {
        // A manual line teaches the ranker only when it resembles a candidate the core scored.
        val m = model.markup ?: return
        if (d.kind != DrawKind.TrendLine && d.kind != DrawKind.Ray) return
        val match = closestCandidate(d, m.trendLines, model) ?: return
        scope.launch {
            runCatching { session.client.postLabel(CoreLabel(symbol = model.symbol, timeframe = model.timeframe, kind = if (d.source == "manual") "manual" else "keep", features = match.features, positive = positive)) }
        }
    }

    // Sending one or more moved levels (e.g. SL + TP staged together) in a
    // single atomic broker modify call, updating local model state immediately
    // so rapid consecutive drags never clobber an in-flight SL/TP move.
    fun applyPendingEdit(edit: com.golddesk.mobile.chart.PendingTradeEdit) {
        val digits = model.spec.digits
        val summary = buildList {
            edit.entry?.let { add("Entry → ${String.format(Locale.UK, "%.${digits}f", it)}") }
            edit.sl?.let { add("Stop → ${String.format(Locale.UK, "%.${digits}f", it)}") }
            edit.tp?.let { add("Target → ${String.format(Locale.UK, "%.${digits}f", it)}") }
        }.joinToString(" · ")
        scope.launch {
            runCatching {
                if (edit.isOrder) {
                    val o = model.orders.first { it.ticket == edit.ticket }
                    val newEntry = edit.entry ?: o.price
                    val newSl = edit.sl ?: o.sl
                    val newTp = edit.tp ?: o.tp
                    model.orders = model.orders.map {
                        if (it.ticket == edit.ticket) it.copy(price = newEntry, sl = newSl, tp = newTp) else it
                    }
                    model.touch()
                    session.client.mutate(CoreCommands.modifyOrder(o.ticket, newEntry, newSl, newTp))
                } else {
                    val p = model.positions.first { it.ticket == edit.ticket }
                    val newSl = edit.sl ?: p.sl
                    val newTp = edit.tp ?: p.tp
                    model.positions = model.positions.map {
                        if (it.ticket == edit.ticket) it.copy(sl = newSl, tp = newTp) else it
                    }
                    model.touch()
                    session.client.mutate(CoreCommands.modifyPosition(p.ticket, newSl, newTp))
                }
            }.onSuccess { r ->
                if (r.ok) onInfo(summary)
                else onError(IllegalStateException(r.error))
                session.refresh()
            }.onFailure { e ->
                onError(e)
                session.refresh()
            }
        }
    }

    fun applyTradeLine(line: TradeLine, price: Double) {
        val edit = com.golddesk.mobile.chart.PendingTradeEdit(
            ticket = line.ticket,
            isOrder = line.isOrder,
            isBuy = line.isBuy,
            sl = if (line.role == "sl") price else null,
            tp = if (line.role == "tp") price else null,
            entry = if (line.role == "entry") price else null,
            origSl = if (line.role == "sl") line.price else null,
            origTp = if (line.role == "tp") line.price else null,
            origEntry = if (line.role == "entry") line.price else null,
        )
        applyPendingEdit(edit)
    }

    // The chart is the screen. Above it, one slim strip: the market, its
    // price, the timeframes and the way into every other chart setting. Below
    // it, the open trades and the buy / sell bar. Landscape drops both.
    // Bars before the oldest on screen: asked for when the chart is panned
    // to (or zoomed out to) its left edge.
    fun loadOlder() {
        val before = oldest
        if (!loadingOlder && before != null) {
            val symbol = model.symbol; val timeframe = model.timeframe; val series = model.series
            loadingOlder = true
            scope.launch {
                val result = runCatching { com.golddesk.mobile.data.ChartBars.load(session.client, symbol, timeframe, 300, before) }
                if (model.series === series && model.symbol == symbol && model.timeframe == timeframe) {
                    result.onSuccess { older -> if (older.isNotEmpty()) { model.prependBars(older); oldest = older.first().time } else oldest = null }
                    loadingOlder = false
                }
            }
        }
    }

    // The one-click Sell | size | Buy bar, at the top or the bottom as chosen;
    // turned sideways it stays, as one tight row.
    val orderDrag = remember(session, model) { OrderDrag() }
    val tradeBar: @Composable () -> Unit = {
        OrderBar(
            drag = orderDrag, onDrop = { buy, price -> wheelAt = null; startOrder(model, parts, session, tradeDefaults, buy, price, null, onInfo) },
            model = model, session = session, defaults = tradeDefaults.forMarket(session.state?.specs?.get(model.symbol)), oneClick = oneClick, asksOneClick = parts::asksOneClick, attachProtection = attachProtection, stopRule = stopRule,
            changed = quickChangeUnread,
            expanded = showOrderBar,
            top = orderBarPosition == "top",
            compact = fullScreen,
            floating = orderBarPosition == "chart",
            onSettings = { showTradeSettings = true },
            onTicket = { buy, type -> ticket = TicketPrefill(buy = buy, type = type) },
            // Persist immediately: the size you left on the bar is the size you
            // expect next time you open the chart.
            onStep = { next ->
                prefs.saveQuickTrade(model.symbol, next)
                tradeDefaults = prefs.quickTrade(model.symbol)
            },
            mostOk = { lots -> prefs.mostSizeOk(model.symbol, lots) }, onMostOk = { lots -> prefs.allowMostSize(model.symbol, lots) },
            onError = onError, onInfo = onInfo,
        )
    }
    // What is marked on the chart for reading: this market's take-partial points, and the reader's levels when asked.
    var readMarks by remember(model.symbol, model.timeframe) { mutableStateOf<List<com.golddesk.mobile.chart.ChartMark>>(emptyList()) }
    // Each open trade's take-partial plan: (ticket, is a pending order, plan). They are drawn as draggable lines.
    var partialPlans by remember(model.symbol) { mutableStateOf<List<Triple<Long, Boolean, com.golddesk.mobile.data.PartialPlan>>>(emptyList()) }
    var partialReload by remember { mutableStateOf(0) }
    var partialMenu by remember { mutableStateOf<com.golddesk.mobile.chart.PartialLine?>(null) }
    var takePartAt by remember { mutableStateOf<Double?>(null) }
    val partialTickets = model.positions.filter { it.symbol == model.symbol }.map { it.ticket to false } +
        model.orders.filter { it.symbol == model.symbol }.map { it.ticket to true }
    LaunchedEffect(session, model.symbol, partialTickets, partialReload, session.partialsVersion) {
        while (true) {
            partialPlans = partialTickets.mapNotNull { (ticket, isOrder) ->
                val plan = try { session.client.tradePartials(ticket, isOrder) } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
                plan?.let { Triple(ticket, isOrder, it) }
            }
            com.golddesk.mobile.engine.visibleDelay(15_000)
        }
    }
    // The assistant (T8): chart-only actions run through the same calls the chart's own controls use, and say what they did, with Undo.
    val assistantSupported = rememberAssistantSupported(session)
    var assistantOpen by remember { mutableStateOf(false) }
    var assistantDone by remember { mutableStateOf<Pair<String, (() -> Unit)?>?>(null) }
    var assistantMarks by remember(model.symbol) { mutableStateOf<List<com.golddesk.mobile.chart.ChartMark>>(emptyList()) }
    var pendingTicket by remember { mutableStateOf<Pair<String, TicketPrefill>?>(null) }
    fun runAssistant(action: AssistantAction, words: String): String? {
        when (action) {
            is AssistantAction.OpenChart -> {
                // The market picker and the timeframe picker: the same two fields they set.
                val sym = resolveAssistantSymbol(action.symbol, markets, session.state?.specs?.keys.orEmpty())
                if (sym !in symbols && (markets.restricted || session.state?.specs?.containsKey(sym) != true)) return "That market is not on this chart"
                val tf = action.timeframe
                if (tf != null && tf !in TIMEFRAMES) return "That timeframe is not on this chart"
                val before = model.symbol to model.timeframe
                model.symbol = sym
                if (tf != null) model.timeframe = tf
                assistantDone = "Done: $words" to { model.symbol = before.first; model.timeframe = before.second }
            }
            is AssistantAction.AddStudy, is AssistantAction.RemoveStudy -> {
                val adding = action is AssistantAction.AddStudy
                val name = (action as? AssistantAction.AddStudy)?.study ?: (action as AssistantAction.RemoveStudy).study
                val study = AssistantModels.study(name) ?: return "I can't do that yet"
                // The Studies sheet's own toggle: the chart's list, the saved list, then a redraw.
                val ind: Indicator? = when (study) {
                    is AssistantStudy.Average -> Indicator(study.kind, study.period)
                    is AssistantStudy.Vwap -> Indicator(Indicator.VWAP, if (study.week) 7 else 1)
                    AssistantStudy.Bollinger -> Indicator(Indicator.BB, 20)
                    else -> null
                }
                val sub: SubChart? = when (study) {
                    is AssistantStudy.Rsi -> SubChart(SubChart.RSI, study.period)
                    AssistantStudy.Macd -> SubChart(SubChart.MACD)
                    AssistantStudy.Volume -> SubChart(SubChart.VOLUME)
                    else -> null
                }
                if (ind != null) {
                    val on = model.indicators.any { it.id == ind.id }
                    if (adding == on) assistantDone = (if (adding) "Already on the chart: $words" else "Not on the chart: $words") to null
                    else {
                        val before = model.indicators
                        fun put(list: List<Indicator>) { model.indicators = list; prefs.indicators = Indicator.serialise(list); model.touch() }
                        put(if (adding) before + ind else before.filterNot { it.id == ind.id })
                        assistantDone = "Done: $words" to { put(before) }
                    }
                } else if (sub != null) {
                    val on = model.subCharts.any { it.id == sub.id }
                    if (adding == on) assistantDone = (if (adding) "Already on the chart: $words" else "Not on the chart: $words") to null
                    else {
                        val before = model.subCharts
                        fun put(list: List<SubChart>) { model.subCharts = list; prefs.subCharts = SubChart.serialise(list); model.touch() }
                        put(if (adding) before + sub else before.filterNot { it.id == sub.id })
                        assistantDone = "Done: $words" to { put(before) }
                    }
                } else return "I can't do that yet"
            }
            is AssistantAction.DrawLevel -> {
                // A horizontal line as the drawing tools make it: kept in the list, saved, shared like any line.
                val line = Drawing(symbol = model.symbol, kind = DrawKind.HLine, points = listOf(Pt(System.currentTimeMillis() / 1000, action.price)))
                model.drawings = model.drawings + line
                persist(line)
                assistantDone = "Done: $words" to {
                    // The drawing editor's delete.
                    model.drawings = model.drawings.filter { it.id != line.id }
                    if (model.selectedId == line.id) model.selectedId = null
                    sharedCharts?.localDeleted(line.symbol, line.id)
                    scope.launch { runCatching { session.client.deleteDrawing(line.id) }; drawingsChanged++ }
                }
            }
            is AssistantAction.MarkPrice -> {
                val mark = com.golddesk.mobile.chart.ChartMark("Marked", action.price, false)
                assistantMarks = assistantMarks + mark
                assistantDone = "Done: $words" to { assistantMarks = assistantMarks - mark }
            }
            is AssistantAction.ToggleOverlay -> {
                val key = when (action.overlay) {
                    "structure" -> Overlay.STRUCTURE
                    "fvg" -> Overlay.FVG
                    "ifvg" -> Overlay.IFVG
                    "levels" -> Overlay.LEVELS
                    "sessions" -> Overlay.SESSIONS
                    "swings" -> Overlay.SWINGS
                    else -> return "I can't do that yet"
                }
                val on = key in model.overlays
                if (action.show == on) {
                    assistantDone = (if (action.show) "Already shown: $words" else "Already hidden: $words") to null
                } else {
                    val before = model.overlays
                    fun put(next: Set<String>) { model.overlays = next; prefs.overlays = next; model.touch() }
                    put(if (action.show) before + key else before - key)
                    assistantDone = "Done: $words" to { put(before) }
                }
            }
            else -> return "I can't do that yet"
        }
        return null
    }
    // Today hands the chart its job and opens it: run it here, once.
    val assistantJob = AssistantBus.chart
    LaunchedEffect(assistantJob) {
        when (assistantJob) {
            is AssistantChartJob.Act -> { AssistantBus.chart = null; runAssistant(assistantJob.action, assistantJob.words)?.let { assistantDone = it to null } }
            is AssistantChartJob.Ticket -> { AssistantBus.chart = null; pendingTicket = assistantJob.symbol to assistantJob.prefill }
            null -> {}
        }
    }
    // An order for another market: switch to it first (a market change clears the ticket), then open the ticket on it.
    LaunchedEffect(model.symbol, pendingTicket) {
        val p = pendingTicket ?: return@LaunchedEffect
        if (p.first != model.symbol) { model.symbol = p.first; return@LaunchedEffect }
        ticket = p.second; pendingTicket = null
    }
    LaunchedEffect(readMarks, assistantMarks) { model.marks = readMarks + assistantMarks }
    // The plans as chart lines: open points only, nearest the entry first, with the side and entry of the trade they belong to.
    LaunchedEffect(partialPlans, model.positions, model.orders, model.symbol) {
        model.partialLines = partialPlans.flatMap { (ticket, isOrder, plan) ->
            val pos = if (isOrder) null else model.positions.firstOrNull { it.ticket == ticket && it.symbol == model.symbol }
            val ord = if (isOrder) model.orders.firstOrNull { it.ticket == ticket && it.symbol == model.symbol } else null
            val buy = pos?.isBuy ?: ord?.isBuy
            val entry = pos?.priceOpen ?: ord?.price
            if (buy == null || entry == null) emptyList()
            else com.golddesk.mobile.chart.PartialLines.ordered(plan.points.filter { !it.done }, entry)
                .mapIndexed { i, p -> com.golddesk.mobile.chart.PartialLine(ticket, isOrder, buy, entry, i, p.price, p.closePct) }
        }
        model.touch()
    }
    // Close a trade and open the other way. It asks first unless one-click is on, and a no is never passed over.
    var reverseAsk by remember(session) { mutableStateOf<com.golddesk.mobile.data.CorePosition?>(null) }
    var reversing by remember(session) { mutableStateOf(false) }
    fun reverseNow(p: com.golddesk.mobile.data.CorePosition) {
        if (reversing) return
        reversing = true
        scope.launch {
            try {
                val res = session.client.flipPosition(p.ticket)
                fun words(key: String) = (res[key] as? kotlinx.serialization.json.JsonPrimitive)?.content?.takeIf { it.isNotBlank() && it != "null" }
                // The engine only carries a level over when the trader's own rules need one; say which it did.
                fun level(key: String) = ((res["plan"] as? kotlinx.serialization.json.JsonObject)?.get(key) as? kotlinx.serialization.json.JsonPrimitive)?.content?.toDoubleOrNull() ?: 0.0
                val given = listOfNotNull("stop".takeIf { level("new_sl") > 0.0 }, "target".takeIf { level("new_tp") > 0.0 }).joinToString(" and ")
                if (words("ok") == "true") onInfo("Reversed to ${if (!p.isBuy) "▲ Buy" else "▼ Sell"}." + if (given.isEmpty()) "" else " Your rules need a $given, so it has your old trade's distance.")
                else onError(IllegalStateException(words("detail") ?: words("error") ?: "The trade was not reversed."))
                session.refresh()
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { reversing = false }
        }
    }
    // Anything that moves money asks first, unless 1-click is on.
    var moneyAsk by remember(session) { mutableStateOf<MoneyAsk?>(null) }
    fun askMoney(title: String, text: String, action: String, go: () -> Unit) { if (parts.oneClick) go() else moneyAsk = MoneyAsk(title, text, action, go) }
    moneyAsk?.let { a ->
        AlertDialog(
            onDismissRequest = { moneyAsk = null }, title = { Text(a.title) }, text = { Text(a.text) },
            confirmButton = { TextButton(onClick = { moneyAsk = null; a.go() }) { Text(a.action) } },
            dismissButton = { TextButton(onClick = { moneyAsk = null }) { Text("Cancel") } },
        )
    }
    fun askReverse(p: com.golddesk.mobile.data.CorePosition) { if (parts.oneClick) reverseNow(p) else reverseAsk = p }
    reverseAsk?.let { p ->
        val lots = String.format(Locale.UK, "%.2f", p.volume)
        AlertDialog(
            onDismissRequest = { reverseAsk = null },
            title = { Text("Reverse ${marketName(p.symbol)}?") },
            text = { Text("Closes your ${if (p.isBuy) "▲ buy" else "▼ sell"} of $lots lots, then opens a ${if (p.isBuy) "▼ sell" else "▲ buy"} of the same size." +
                if (session.paper != null) " The new trade has no stop or target until you set them."
                else " The new trade has no stop or target, unless your own rules need one. Then it keeps your old trade's distance.") },
            confirmButton = { TextButton(onClick = { reverseAsk = null; reverseNow(p) }) { Text("Reverse") } },
            dismissButton = { TextButton(onClick = { reverseAsk = null }) { Text("Cancel") } },
        )
    }
    // Dropping a line saves it after a short pause (another drop of the same trade replaces the wait); a refusal is said and the line goes back.
    val partialSaves = remember { HashMap<Long, kotlinx.coroutines.Job>() }
    fun partialPlanOf(ticket: Long, isOrder: Boolean) = partialPlans.firstOrNull { it.first == ticket && it.second == isOrder }?.third
    fun showPartialPlan(ticket: Long, isOrder: Boolean, points: List<com.golddesk.mobile.data.PartialPoint>) {
        partialPlans = partialPlans.map { if (it.first == ticket && it.second == isOrder) Triple(ticket, isOrder, it.third.copy(points = points)) else it }
    }
    fun savePartialsSoon(ticket: Long, isOrder: Boolean, points: List<com.golddesk.mobile.data.PartialPoint>) {
        val breakeven = partialPlanOf(ticket, isOrder)?.breakevenAfterFirst ?: false
        showPartialPlan(ticket, isOrder, points)
        partialSaves[ticket]?.cancel()
        partialSaves[ticket] = scope.launch {
            delay(600)
            try {
                session.client.putTradePartials(ticket, com.golddesk.mobile.data.PartialPointsRequest(points, breakeven), isOrder)
                onInfo("Partial moved")
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { onError(e) }
            partialReload++
        }
    }
    fun partialDropped(line: com.golddesk.mobile.chart.PartialLine, dropped: Double) {
        val plan = partialPlanOf(line.ticket, line.isOrder) ?: return
        val open = com.golddesk.mobile.chart.PartialLines.ordered(plan.points.filter { !it.done }, line.entry)
        when (val r = com.golddesk.mobile.chart.PartialLines.move(open, line.index, dropped, line.buy, line.entry, model.spec.tickSize)) {
            is com.golddesk.mobile.chart.PartialEdit.Ok -> savePartialsSoon(line.ticket, line.isOrder, r.points)
            is com.golddesk.mobile.chart.PartialEdit.Refused -> onError(IllegalStateException(r.reason))
        }
    }
    fun removePartial(line: com.golddesk.mobile.chart.PartialLine) {
        val plan = partialPlanOf(line.ticket, line.isOrder) ?: return
        val open = com.golddesk.mobile.chart.PartialLines.ordered(plan.points.filter { !it.done }, line.entry)
        scope.launch {
            try {
                if (open.size <= 1) session.client.clearTradePartials(line.ticket, line.isOrder)
                else session.client.putTradePartials(line.ticket, com.golddesk.mobile.data.PartialPointsRequest(com.golddesk.mobile.chart.PartialLines.remove(open, line.index), plan.breakevenAfterFirst), line.isOrder)
                onInfo("Partial removed")
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { onError(e) }
            partialReload++
        }
    }
    // This market's closed trades of the last four weeks, drawn on the candles; read in the background.
    var pastOn by remember { mutableStateOf(prefs.pastTradesOnChart) }
    LaunchedEffect(session, model.symbol, pastOn) {
        if (!pastOn) { model.pastTrades = emptyList(); return@LaunchedEffect }
        while (true) {
            val now = System.currentTimeMillis() / 1000
            val trades = try { aggregateTrades(session.client.deals(now - 28 * 86_400, now + 86_400)) } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
            if (trades != null) model.pastTrades = trades.filter { it.symbol == model.symbol }.map {
                com.golddesk.mobile.chart.PastTrade(it.openTime, it.entry, it.closeTime, it.exit, it.side == "buy", it.net)
            }
            com.golddesk.mobile.engine.visibleDelay(5 * 60_000L)
        }
    }
    if (infoOpen) MarketInfoSheet(remember { alertHub() }, model.symbol, markets.label(model.symbol), model.bid) { infoOpen = false }
    if (readOpen) MarketReadSheet(session, model.symbol, model.timeframe, markets.label(model.symbol),
        marked = readMarks.isNotEmpty(), onMark = { readMarks = it.orEmpty() }) { readOpen = false }
    // What the menu or the search asked the chart to open.
    OnPageStart(Screen.Chart::class) { part ->
        when (part) {
            "layout" -> parts.layoutOpen = true
            "studies" -> { studyTarget = null; toolsTab = "Studies" }
            "draw" -> toolsTab = "Draw"
            "view" -> toolsTab = "View"
            "trade" -> toolsTab = "Trade"
            "views" -> savedViewsOpen = true
            "shared" -> if (shareGate?.anything == true) sharingOpen = true else onInfo("Shared charts show here once you are signed in to a brand that shares them.")
            "orderflow" -> if (orderFlow.eligible) orderFlowSettingsOpen = true else onInfo("There is no order flow data for ${markets.label(model.symbol)} yet. Settings, Order flow data connects your own.")
            "ladder" -> domLadderOpen = true
            "data" -> infoOpen = true
            "read" -> readOpen = true
            "onetap" -> showTradeSettings = true
        }
    }
    // A market picked elsewhere (Today's watchlist) opens here, once.
    LaunchedEffect(ChartRequest.symbol) { ChartRequest.symbol?.let { model.symbol = it; ChartRequest.symbol = null } }
    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        if (!fullScreen) {
            ChartToolbar(
                marketLabel = markets.label(model.symbol),
                symbols = symbols, labelOf = { markets.label(it) }, onSymbol = { model.symbol = it },
                crosshairOn = model.crosshair != null,
                onCrosshair = {
                    parts.show(com.golddesk.mobile.chart.ChartShown.CROSSHAIR, true)
                    model.crosshairAnchor = null
                    model.crosshair = if (model.crosshair != null) null else model.state.plotWidth / 2 to model.state.plotHeight / 2
                },
                onStudies = { toolsTab = "Studies" },
                timeframe = model.timeframe,
                favourites = favouriteTfs,
                onPickTimeframe = { model.timeframe = it },
                onMoreTimeframes = { tfPickerOpen = true },
                countdown = model.secondsToBarClose()?.let { com.golddesk.mobile.chart.Timeframes.countdown(it) },
                onDraw = { toolsTab = "Draw" },
                onSettings = { toolsTab = "View" },
                shows = chartShows(model, parts),
                groups = listOf(
                    ChartMenuGroup("Trade", listOf(
                        ToolbarAction("Order ticket") { ticket = TicketPrefill(buy = true) },
                        ToolbarAction(if (parts.oneClick) "1-click: on" else "1-click: off") { parts.pressOneClick() },
                        ToolbarAction("Plan stop and target") {
                            val px = model.bid.takeIf { it > 0 } ?: model.series.let { if (it.size > 0) it.closes[it.size - 1] else 0.0 }
                            if (px > 0) {
                                model.bracketDraft = com.golddesk.mobile.chart.BracketDraft.around(true, px, model.markup?.atr ?: 0.0, model.spec, prefs.riskPct)
                                model.touch()
                            }
                        },
                        ToolbarAction("Trades on this chart") { sheetOpen = true },
                        ToolbarAction(if (domLadderOpen) "Close price ladder" else "Price ladder") { domLadderOpen = !domLadderOpen },
                        ToolbarAction("Size, stop and target") { showTradeSettings = true },
                    )),
                    ChartMenuGroup(LOOK_GROUP, listOf(
                        ToolbarAction("Layout") { parts.layoutOpen = true },
                        ToolbarAction("Saved views") { savedViewsOpen = true },
                        ToolbarAction("Higher timeframe zones: ${htfTf ?: "off"}", stays = true) {
                            htfTf = when (htfTf) { null -> "H1"; "H1" -> "H4"; else -> null }
                        },
                    ), line = "Colours, layout and saved views"),
                    ChartMenuGroup("Tools", listOf(
                        ToolbarAction(if (model.replaySession.active) "Exit bar replay" else "Bar replay") {
                            if (model.replaySession.active) {
                                val full = model.replaySession.bars
                                model.replaySession = com.golddesk.mobile.chart.BarReplaySession()
                                if (full.isNotEmpty()) model.setBars(full)
                            } else if (model.series.size >= 25) {
                                val all = (0 until model.series.size).map { model.series.bar(it) }
                                val spec = model.spec
                                val pipVal = spec.pipValue(1.0)
                                val balance = session.state?.let { if (it.balance > 0.0) it.balance else it.equity } ?: 0.0
                                if (pipVal <= 0.0 || spec.pipSize <= 0.0 || balance <= 0.0) {
                                    onInfo("Replay sizes its trades from your account. Wait for it to connect, then try again.")
                                } else {
                                    val started = com.golddesk.mobile.chart.BarReplaySession(
                                        startBalance = balance,
                                        pipSize = spec.pipSize,
                                        pipValuePerLot = pipVal,
                                    ).start(all)
                                    model.replaySession = started
                                    model.setBars(started.visibleBars)
                                }
                            } else {
                                onInfo("Wait for candles to load before starting bar replay")
                            }
                        },
                        ToolbarAction("Market data") { infoOpen = true },
                        ToolbarAction("What the chart is showing") { readOpen = true },
                        ToolbarAction("Fast AI (on-device)") { localAiOpen = true },
                        ToolbarAction("Pine Studio") { onOpenPineStudio?.invoke(null) },
                        ToolbarAction("Ask your computer's AI") {
                            val hub = alertHub()
                            if (hub == null) onInfo("Sign in under Account first") else computerChat = hub
                        },
                    ), line = "Bar replay, market data and Pine Studio"),
                    ChartMenuGroup("Go to", morePages.map { ToolbarAction(it.label, onClick = it.onClick) }, line = morePages.take(3).joinToString(", ") { it.label }),
                ),
                onMenu = onMenu,
                onAssistant = if (assistantNav != null && assistantSupported) ({ assistantOpen = true }) else null,
                onAddMarket = { addMarketOpen = true },
                onEditMarkets = { editMarketsOpen = true },
                account = account?.takeIf { model.shows(com.golddesk.mobile.chart.ChartShown.SWITCHES) }, onAccounts = onAccounts,
                onOrder = if (session.connected) ({ parts.orderKindsOpen = true }) else null,
            )
        }
        // What the assistant just did to the chart, in its words, with Undo for that one change.
        assistantDone?.let { done ->
            LaunchedEffect(done) { delay(12_000); if (assistantDone === done) assistantDone = null }
            Surface(color = MaterialTheme.colorScheme.surfaceVariant, modifier = Modifier.fillMaxWidth().testTag("assistant-done")) {
                Row(Modifier.padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(done.first, style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    done.second?.let { undo -> TextButton(onClick = { undo(); assistantDone = null }) { Text("Undo") } }
                    TextButton(onClick = { assistantDone = null }) { Text("OK") }
                }
            }
        }
        // Said once, with the bar hidden or not: the ladder and the widget changed too. Until it is read nothing goes out on one tap.
        if (quickChangeUnread && !showTradeSettings) AlertDialog(
            onDismissRequest = {},
            title = { Text("Add a stop and target to quick trades?") },
            text = { Text("Buy and Sell on the chart used to add them for you. Now they go with neither unless you ask for it. You can change this at any time in Trading settings.") },
            confirmButton = { TextButton(onClick = { showTradeSettings = true }) { Text("Set them up") } },
            dismissButton = { TextButton(onClick = { prefs.quickTradeChangeRead(); quickChangeUnread = false }) { Text("Trade without") } },
        )
        // The row above the chart: a stopped price, what the market is doing, what is on the chart, then Talk and AI. While
        // you talk it is the listening bar instead. None of it is drawn over the chart, where it hid the X that closes a trade.
        // On its side a phone has no height to spare, so it shares the Sell and Buy row.
        val shared = fullScreen && orderBarPosition == "top"
        val largeText = LocalDensity.current.fontScale > 1.2f
        val aboveChart: @Composable (Modifier) -> Unit = { place ->
            if (chartMic.listening || chartMic.working) ChartVoiceBar(
                heard = chartVoicePartial, working = chartMic.working, market = markets.label(model.symbol),
                onCancel = { chartVoicePartial = ""; chartMic.cancel() }, onStop = { chartMic.toggle() }, modifier = place,
            ) else ChartTalkRow(
                onTalk = if (chartMic.available) ({ chartMic.notYet?.let(onInfo); chartMic.toggle() }) else null,
                onAi = { localAiPrompt = null; localAiSpoken = false; localAiOpen = true },
                modifier = place, iconsOnly = shared && largeText,
            ) {
                // Where the view is, is not state of its own: read again whenever the chart is touched.
                @Suppress("UNUSED_VARIABLE") val moved = model.version
                val d = model.spec.digits
                // The price is on Sell and Buy; it is only repeated where they are hidden and there is no toolbar.
                if (fullScreen && !showOrderBar) Text(
                    (if (model.bid > 0) String.format(Locale.UK, "%.${d}f", model.bid) else "—") +
                        (if (model.ask > 0) " / " + String.format(Locale.UK, "%.${d}f", model.ask) else ""),
                    style = MaterialTheme.typography.titleMedium, maxLines = 1, softWrap = false,
                )
                // Say whether this price is current. Without it a feed that
                // has stopped is indistinguishable from a market that has.
                val ageMs = if (model.quoteMs > 0) model.nowMs - model.quoteMs else 0L
                val bias = model.markup?.bias?.takeIf { Overlay.STRUCTURE in model.overlays }
                val brief = bias?.let { b ->
                    b.direction.replaceFirstChar { ch -> ch.uppercase() } +
                        (Regex("(BOS|CHOCH|MSS)[↑↓]").find(b.summary.uppercase())?.value?.let { " · $it" } ?: "")
                }
                val flowShown = orderFlow.eligible && orderFlow.prefs.show
                val pill = listOfNotNull(model.studyStatus, brief, if (flowShown) "Order flow" else null).joinToString(" · ").ifBlank { null }
                ChartStatusRow(
                    staleWords = if (ageMs > 60_000) "Price " + stale(ageMs) + " old" else null,
                    pill = pill,
                    detail = { close ->
                        model.studyStatus?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
                        bias?.let { Text(it.summary, style = MaterialTheme.typography.bodySmall) }
                        TextButton(onClick = { close(); readOpen = true }) { Text("What the chart is showing") }
                        if (flowShown) com.golddesk.mobile.orderflow.OrderFlowChartBar(orderFlow, onSettings = { close(); orderFlowSettingsOpen = true }, onFootprint = { close(); footprintOpen = true })
                        TextButton(onClick = { close(); toolsTab = "View" }) { Text("Chart settings") }
                    },
                )
                // Offered once the price scale is far from where it would fit itself, not after every nudge.
                if (model.state.priceFarFromAuto) TextButton(onClick = { model.state.unlockPrice(); model.touch() }, modifier = Modifier.heightIn(min = MinTap)) {
                    Text("Auto fit", maxLines = 1, softWrap = false)
                }
                ChartOnChart(model, parts, onChartRows(
                    model, prefs, parts, activePineScripts, failedScripts, compareSymbol, compareFailed,
                    onCompareOff = { compareSymbol = null; prefs.chartCompare = "" },
                    saveBox = ::saveBox, turnOff = ::turnOffStudy,
                    onSettings = { key -> studyTarget = key; toolsTab = "Studies" },
                    onScript = onOpenPineStudio?.let { open -> { sc -> open(sc) } },
                ), onAdd = { studyTarget = null; toolsTab = "Studies" })
                if (model.drawings.any { it.source == "ai" || it.id.startsWith("ai-") }) TextButton(onClick = {
                    val toDelete = model.drawings.filter { it.source == "ai" || it.id.startsWith("ai-") }
                    model.drawings = model.drawings.filterNot { it.source == "ai" || it.id.startsWith("ai-") }
                    model.touch()
                    for (d in toDelete) sharedCharts?.localDeleted(d.symbol, d.id)
                    scope.launch {
                        for (d in toDelete) runCatching { session.client.deleteDrawing(d.id) }
                        drawingsChanged++
                    }
                    onInfo("Cleared AI lines on ${markets.label(model.symbol)}")
                }, modifier = Modifier.heightIn(min = MinTap).testTag("chart-clear-ai-lines-button")) { Text("Clear AI lines", maxLines = 1, softWrap = false) }
            }
        }
        // Large text leaves no room for the listening bar's words beside Sell and Buy, so there it goes under them.
        val beside = shared && !(largeText && (chartMic.listening || chartMic.working))
        // Sell and Buy keep one place in this layout whatever is beside them: moved, they would forget an order on its way.
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            // Wide enough that a price on Sell or Buy is never cut short.
            val bar = if (!beside) 1f else if (largeText) 0.63f else 0.55f
            Column(Modifier.weight(bar)) { if (orderBarPosition == "top") tradeBar() }
            if (beside) aboveChart(Modifier.weight(1f - bar))
        }
        if (!beside) aboveChart(Modifier)

        ChartPanes(split, Modifier.weight(1f).fillMaxWidth(), onResize = { i, f -> split = split.resized(i, f) }) { index, paneModifier ->
            if (index != split.focus) WatchPane(
                switchedOff = model.switchedOff,
                session = session, pane = split.panes[index], choices = symbols, markets = markets, lineChart = model.lineChart,
                onPane = { p -> split = split.withPane(index, p) }, onFocus = { focusPane(index) }, onError = readError, modifier = paneModifier,
                linkedTime = link?.takeIf { it.first != index }?.second,
                onCrosshairTime = { t -> link = if (t != null) index to t else link?.takeIf { it.first != index } },
            ) else Box(paneModifier.background(MaterialTheme.colorScheme.background)) {
                // Everything drawn over the chart has to stop where the price axis
                // starts. The axis sizes itself to its widest label, so gold's
                // five-figure prices make it wider than bitcoin's — a fixed inset
                // is why the header ran under the numbers and "Auto fit" sat on
                // top of them.
                val axisInset = with(LocalDensity.current) { model.state.priceAxisPx.toDp() } + 4.dp
                ChartCanvas(
                    model = model,
                    modifier = Modifier.onGloballyPositioned { orderDrag.chart = it },
                    onDrawingChanged = { d -> persist(d) },
                    onDrawingCreated = { d ->
                        persist(d); labelFor(d, true)
                        if (d.kind == DrawKind.Text) drawingEditorId = d.id
                    },
                    onTradeLineDragged = { line, price -> applyTradeLine(line, price) },
                    onPartialLineDragged = { line, price -> partialDropped(line, price) },
                    onPartialLineTapped = { line -> partialMenu = line },
                    onAlertLineDragged = { line, price ->
                        val label = String.format(Locale.UK, "%.${model.spec.digits}f", price)
                        model.alertLines = model.alertLines.map { if (it.id == line.id) it.copy(price = price) else it }
                        scope.launch {
                            val current = runCatching { com.golddesk.mobile.data.PriceAlertSync.pull(alertHub(), session.client) }.getOrNull()
                                ?.alerts?.firstOrNull { it.id == line.id }
                            if (current == null) { refreshAlertLines(); return@launch }
                            saveAlert(line.id, current.movedTo(price), "Alert moved to $label")
                        }
                    },
                    onDrawingTapped = { drawingEditorId = it.id },
                    onTradeLineTapped = { line -> lineMenu = line },
                    onTagClose = { line -> tagCloseAsk = line },
                    autoConfirmDrag = prefs.dragAutoConfirm,
                    onNeedOlder = ::loadOlder,
                    // Holding the chart reads a level; it does not open a ticket.
                    // "Order here" on the crosshair bar is how you act on one.
                    onLongPressPrice = { _, _ -> },
                    onQuickMenu = { wheelAt = it },
                    onOrderPrice = { price -> model.orderSide?.let { startOrder(model, parts, session, tradeDefaults, it, price, parts.wantedKind, onInfo) } },
                    onStudyBox = ::saveBox,
                    onStudyOff = ::turnOffStudy,
                    underlay = if (orderFlow.active && orderFlow.link != null) ({
                        // Read so new order flow redraws the chart, at most about 30 times a second.
                        @Suppress("UNUSED_VARIABLE") val tick = orderFlow.tick.value
                        orderFlow.painter.drawUnder(this, model, orderFlow.link.store, orderFlow.prefs, orderFlow.offset(), ProfitGreen, LossRed)
                    }) else null,
                    overlay = if (orderFlow.active && orderFlow.link != null) ({
                        @Suppress("UNUSED_VARIABLE") val tick = orderFlow.tick.value
                        orderFlow.painter.drawOver(this, model, orderFlow.link.store, orderFlow.prefs, orderFlow.offset(), ProfitGreen, LossRed, com.golddesk.mobile.ui.Palette.axisText)
                        if (orderFlow.prefs.profile) orderFlow.profilePainter.draw(this, model, orderFlow.link.store, orderFlow.offset(), com.golddesk.mobile.ui.Palette.axisText)
                        if (orderFlow.prefs.imbalance) orderFlow.imbalancePainter.draw(this, model, orderFlow.link.store, orderFlow.offset(), ProfitGreen, LossRed)
                    }) else null,
                )
                OrderDragLine(orderDrag, model)
                wheelAt?.let { at ->
                    ChartQuickPanel(
                        at = at, model = model, parts = parts,
                        favourites = favouriteTfs.ifEmpty { com.golddesk.mobile.chart.Timeframes.DEFAULT_FAVOURITES },
                        canOrder = session.connected && model.bid > 0 && !model.replaySession.active,
                        onTab = { toolsTab = it },
                        onOrder = { buy, price -> startOrder(model, parts, session, tradeDefaults, buy, price, null, onInfo) },
                        onAlert = { price ->
                            saveAlert(null, com.golddesk.mobile.data.AlertDraft(symbol = model.symbol,
                                trigger = com.golddesk.mobile.data.AlertTrigger("cross", level = price, direction = "either")), "Alert added at ${com.golddesk.mobile.chart.ChartOrder.price(price, model.spec.digits)}")
                        },
                        onDismiss = { wheelAt = null },
                    )
                }
                // No account answering and nothing to draw: say what would put
                // prices here and offer it, rather than an empty grid.
                val noPrices = !session.connected && model.series.size == 0
                // An account is set up but not answering: say so, never a raw socket error,
                // and never ask for an account the user already connected.
                if (noPrices) ChartConnectPrompt(onConnect, Modifier.align(Alignment.Center),
                    title = "Not connected to your account. Live prices return when it reconnects.", action = "Check the connection")
                else if (loading) Text("Loading…", Modifier.align(Alignment.Center), color = MaterialTheme.colorScheme.onSurfaceVariant)
                // Said quietly in the corner, not over the chart: the price is
                // already tradeable while this finishes.
                if (!loading && overlaysLoading) {
                    Text(
                        "Drawing levels…",
                        Modifier.align(Alignment.BottomStart).padding(start = 8.dp, bottom = 8.dp),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }

                // Drawing is a mode, so it says so and offers the way out. Without
                // this the only exit was a menu three taps deep.
                model.tool?.let { tool ->
                    Surface(
                        color = MaterialTheme.colorScheme.primary.copy(alpha = 0.16f),
                        modifier = Modifier.align(Alignment.TopCenter).padding(top = 6.dp).clip(RoundedCornerShape(20.dp)),
                    ) {
                        Row(Modifier.padding(start = 14.dp, end = 4.dp, top = 2.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                            val need = tool.points - model.pendingPoints.size
                            Text(
                                "${tool.label} · tap ${if (need == 1) "a point" else "$need points"}",
                                style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary,
                            )
                            TextButton(onClick = { model.tool = null; model.pendingPoints = emptyList() }) { Text("Done") }
                        }
                    }
                }
                // The crosshair is a mode too: it says what it is reading, offers
                // the one action you would want at that level, and says how to
                // put it away. Holding the chart used to open an order ticket,
                // which is not what a long press means on any other platform.
                model.crosshair?.let { c ->
                    val price = model.roundPrice(
                        if (model.magnet) model.snappedPriceAt(c.first, c.second) else model.priceAt(c.second)
                    )
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.92f),
                        // Above the time axis, where the crosshair writes its time.
                        modifier = Modifier.align(Alignment.BottomCenter)
                            .padding(bottom = with(LocalDensity.current) { model.state.timeAxisPx.toDp() } + 6.dp)
                            .clip(RoundedCornerShape(20.dp)),
                    ) {
                        Row(Modifier.padding(start = 14.dp, end = 4.dp, top = 2.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                String.format(Locale.UK, "%.${model.spec.digits}f", price),
                                style = MaterialTheme.typography.labelLarge,
                            )
                            TextButton(onClick = { ticket = TicketPrefill(price = price); model.crosshair = null }) { Text("Order here") }
                            TextButton(onClick = {
                                val mid = model.bid.takeIf { it > 0 } ?: price
                                val buy = price <= mid
                                model.bracketDraft = com.golddesk.mobile.chart.BracketDraft.around(buy, price, model.markup?.atr ?: 0.0, model.spec, prefs.riskPct)
                                model.crosshair = null
                                model.touch()
                            }) { Text("Bracket here") }
                            TextButton(onClick = {
                                model.crosshair = null
                                val label = String.format(Locale.UK, "%.${model.spec.digits}f", price)
                                saveAlert(null, com.golddesk.mobile.data.AlertDraft(symbol = model.symbol,
                                    trigger = com.golddesk.mobile.data.AlertTrigger("cross", level = price, direction = "either")), "Alert added at $label")
                            }) { Text("Add alert here") }
                            if (model.positions.any { it.symbol == model.symbol } || model.orders.any { it.symbol == model.symbol }) {
                                TextButton(onClick = { takePartAt = price; model.crosshair = null }) { Text("Take part here") }
                            }
                            TextButton(onClick = { model.crosshair = null }) { Text("Done") }
                        }
                    }
                }
                // Sell and Buy over the chart, bottom left, clear of the price
                // axis and the time axis: the candles keep the screen.
                if (orderBarPosition == "chart") Column(Modifier.align(Alignment.BottomStart).padding(start = 8.dp, end = axisInset, bottom = 30.dp)) { tradeBar() }
                // Scrolled back through time: one small arrow, bottom left (the trades' labels are on the right),
                // returns to the forming candle. Following live, it is gone.
                // Older candles load on their own as you reach the left edge.
                val timeAxisDp = with(LocalDensity.current) { model.state.timeAxisPx.toDp() }
                if (model.state.farFromLatest && model.crosshair == null && model.pendingEdit == null && !noPrices && model.series.size > 0) {
                    JumpToLatestButton(
                        onClick = { model.state.snapToLatest(); model.touch() },
                        modifier = Modifier.align(Alignment.BottomStart).padding(start = 8.dp, bottom = timeAxisDp + if (orderBarPosition == "chart") 90.dp else 6.dp),
                    )
                }
                if (loadingOlder) HistoryLoadingEdge(Modifier.align(Alignment.TopStart).padding(bottom = timeAxisDp))
                // A level moved but not yet sent. It sits on the chart, above the bottom
                // bar and clear of the price axis, so the candles and the new level stay
                // visible while you decide -- which is the whole point of dragging it
                // there rather than typing a number into a dialog.
                LaunchedEffect(shown) { if (!shown) model.pendingEdit = null }
                model.pendingEdit?.takeIf { shown }?.let { edit ->
                    val fromPos = if (!edit.isOrder) model.positions.firstOrNull { it.ticket == edit.ticket } else null
                    val fromOrd = if (edit.isOrder) model.orders.firstOrNull { it.ticket == edit.ticket } else null
                    val entryRef = edit.entry ?: fromPos?.priceOpen ?: fromOrd?.price
                    val digits = model.spec.digits
                    val pip = model.spec.pipSize
                    val perPip = fromPos?.let { model.spec.pipValue(it.volume) } ?: 0.0
                    val currency = session.state?.currency.orEmpty()
                    Surface(
                        modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = timeAxisDp + 6.dp),
                        shape = MaterialTheme.shapes.large,
                        color = MaterialTheme.colorScheme.surfaceVariant,
                        tonalElevation = 6.dp,
                    ) {
                        Row(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                fun levelDetail(orig: Double?, price: Double): String = buildString {
                                    if (orig != null) append(String.format(Locale.UK, "from %.${digits}f", orig))
                                    val away = entryRef?.let { e -> if (pip > 0) (price - e) / pip * (if (edit.isBuy) 1 else -1) else null }
                                    if (away != null) {
                                        if (isNotEmpty()) append(" · ")
                                        append(String.format(Locale.UK, "%+.0f pips", away))
                                        if (perPip > 0) append(" · " + com.golddesk.mobile.data.Money.format(perPip * away, currency, signed = true))
                                    }
                                }
                                edit.entry?.let { p ->
                                    Text(
                                        "Entry → ${String.format(Locale.UK, "%.${digits}f", p)}",
                                        style = MaterialTheme.typography.titleSmall,
                                        color = MaterialTheme.colorScheme.onSurface,
                                    )
                                    edit.origEntry?.let { orig ->
                                        Text(
                                            String.format(Locale.UK, "from %.${digits}f", orig),
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                }
                                edit.sl?.let { p ->
                                    Text(
                                        "Stop → ${String.format(Locale.UK, "%.${digits}f", p)}",
                                        style = MaterialTheme.typography.titleMedium,
                                        color = LossRed,
                                    )
                                    val d = levelDetail(edit.origSl, p)
                                    if (d.isNotEmpty()) {
                                        Text(d, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                                edit.tp?.let { p ->
                                    Text(
                                        "Target → ${String.format(Locale.UK, "%.${digits}f", p)}",
                                        style = MaterialTheme.typography.titleMedium,
                                        color = ProfitGreen,
                                    )
                                    val d = levelDetail(edit.origTp, p)
                                    if (d.isNotEmpty()) {
                                        Text(d, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                                if (edit.count == 1 && (edit.sl != null || edit.tp != null)) {
                                    Text(
                                        "Drag ${if (edit.sl != null) "TP" else "SL"} too to apply both together",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                            TextButton(onClick = { model.pendingEdit = null; model.touch() }) { Text("Cancel") }
                            Button(onClick = {
                                val pending = model.pendingEdit
                                model.pendingEdit = null
                                model.touch()
                                if (pending != null) applyPendingEdit(pending)
                            }) { Text(if (edit.count > 1) "Apply all" else "Apply") }
                        }
                    }
                }
                if (shown) ChartOrderOverlay(model, parts, session, stopRule, onInfo,
                    Modifier.align(Alignment.BottomCenter).padding(horizontal = 8.dp).padding(bottom = timeAxisDp + 6.dp))
                // Visual Ghost Bracket HUD (Entry / SL / TP1 / TP2)
                model.bracketDraft?.takeIf { shown }?.let { draft ->
                    val armedNow = session.state?.engine?.armed == true
                    val eq = session.state?.equity ?: 0.0
                    val cur = session.state?.currency.orEmpty()
                    GhostBracketHudBar(
                        draft = draft,
                        spec = model.spec,
                        equity = eq,
                        currency = cur,
                        armed = armedNow,
                        busy = bracketBusy,
                        onUpdate = { next -> model.bracketDraft = next; model.touch() },
                        onPlace = place@{ placed, lots ->
                            if (placed.tp2 != null && session.paper != null) { onError(IllegalStateException("Nothing was sent. A paper account can't close part at the first target by itself. Take off the second target and place it again.")); return@place }
                            bracketBusy = true
                            scope.launch {
                                try {
                                    val tol = (model.spec.pipSize.takeIf { it > 0.0 } ?: 0.1) * 2.0
                                    val kind = placed.orderKind(model.bid, model.ask, tol)
                                    val finalTp = placed.tp2 ?: placed.tp1
                                    val cmd = if (kind == "buy" || kind == "sell") {
                                        CoreCommands.market(model.symbol, placed.isBuy, lots, placed.sl, finalTp, "bracket")
                                    } else {
                                        CoreCommands.pending(model.symbol, kind, lots, placed.entry, placed.sl, finalTp, comment = "bracket")
                                    }
                                    val res = session.client.mutate(cmd)
                                    if (res.ok) {
                                        model.bracketDraft = null
                                        model.touch()
                                        // Attach TP1 partial close + auto-BE if TP2 is also configured
                                        val ticketId = (res.position ?: 0L).takeIf { it > 0L } ?: (res.order ?: 0L)
                                        if (placed.tp2 != null && ticketId > 0L) {
                                            runCatching {
                                                session.client.putTradePartials(
                                                    ticketId,
                                                    com.golddesk.mobile.data.PartialPointsRequest(
                                                        points = listOf(com.golddesk.mobile.data.PartialPoint(price = placed.tp1, closePct = placed.partialClosePct)),
                                                        breakevenAfterFirst = placed.moveBeAtTp1,
                                                    ),
                                                    pending = (kind != "buy" && kind != "sell"),
                                                )
                                            }
                                            partialReload++
                                        }
                                        onInfo("Bracket placed (${String.format(Locale.UK, "%.2f", lots)}L)")
                                    } else {
                                        onError(IllegalStateException(res.error.ifBlank { "Broker refused bracket order" }))
                                    }
                                    session.refresh()
                                } catch (e: CancellationException) {
                                    throw e
                                } catch (e: Exception) {
                                    onError(e)
                                } finally {
                                    bracketBusy = false
                                }
                            }
                        },
                        onCancel = { model.bracketDraft = null; model.touch() },
                        modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = timeAxisDp + 6.dp),
                    )
                }
                // Floating 1-tap action pill when an open position is selected on the chart
                val selPos = model.selectedTicket?.let { tId -> model.positions.firstOrNull { it.ticket == tId && it.symbol == model.symbol } }
                if (selPos != null && shown && model.pendingEdit == null && model.bracketDraft == null && !model.replaySession.active) {
                    val armedNow = session.state?.engine?.armed == true
                    val curPx = if (selPos.isBuy) model.bid else model.ask
                    val mergedWith = mergedTrades(session.state, selPos.ticket)
                    val canBe = Sizing.breakevenAvailable(model.spec, selPos.isBuy, selPos.priceOpen, curPx, selPos.sl)
                    val canHalf = Sizing.canSplit(model.spec, selPos.volume)
                    val halfVol = Sizing.roundVolume(model.spec, selPos.volume / 2.0)
                    FloatingPositionActionPill(
                        position = selPos,
                        currency = session.state?.currency.orEmpty(),
                        canBe = canBe || mergedWith.size > 1,
                        canHalf = mergedWith.size > 1 || canHalf && halfVol >= model.spec.volumeMin,
                        armed = armedNow,
                        onBe = {
                            if (mergedWith.size > 1) groupActions.run(mergedWith, "breakeven") else
                            scope.launch {
                                runCatching { session.client.mutate(CoreCommands.modifyPosition(selPos.ticket, Sizing.roundPrice(model.spec, selPos.priceOpen), selPos.tp)) }
                                    .onSuccess { r -> if (r.ok) onInfo("Stop moved to breakeven") else onError(IllegalStateException(r.error)); session.refresh() }
                                    .onFailure(onError)
                            }
                        },
                        onHalf = {
                            if (mergedWith.size > 1) groupActions.run(mergedWith, "half") else
                            scope.launch {
                                runCatching { session.client.mutate(CoreCommands.close(selPos.ticket, halfVol)) }
                                    .onSuccess { r -> if (r.ok) onInfo("Closed 50% (${String.format(Locale.UK, "%.2f", halfVol)}L)") else onError(IllegalStateException(r.error)); session.refresh() }
                                    .onFailure(onError)
                            }
                        },
                        onClose = {
                            model.selectedTicket = null
                            if (mergedWith.size > 1) groupActions.run(mergedWith, "close") else
                            scope.launch {
                                runCatching { session.client.mutate(CoreCommands.close(selPos.ticket)) }
                                    .onSuccess { r -> if (r.ok) onInfo("Position closed") else onError(IllegalStateException(r.error)); session.refresh() }
                                    .onFailure(onError)
                            }
                        },
                        onReverse = { model.selectedTicket = null; askReverse(selPos) },
                        onCard = {
                            val slice = (0 until model.series.size).map { model.series.bar(it) }
                            val card = com.golddesk.mobile.chart.TradeCardExporter.fromPosition(
                                selPos, model.timeframe, curPx, session.state?.currency.orEmpty(), model.spec.digits, com.golddesk.mobile.BuildConfig.BRAND_NAME,
                            )
                            val png = com.golddesk.mobile.chart.TradeCardExporter.renderPng(card, slice)
                            val ok = com.golddesk.mobile.chart.TradeCardExporter.sharePng(workspaceCtx, png, selPos.symbol)
                            if (ok) onInfo("Annotated trade card ready") else onInfo("Could not open share sheet")
                        },
                        onDismiss = { model.selectedTicket = null },
                        modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = timeAxisDp + 6.dp),
                    )
                }
                // Pinned Favorite Drawing floating dock (left edge, 1-tap quick tools)
                if ((model.favoriteDockOpen || androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp >= 700 && model.shows(com.golddesk.mobile.chart.ChartShown.TOOLS)) && shown) {
                    Surface(
                        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.92f),
                        shape = RoundedCornerShape(Radius.panel),
                        border = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.align(Alignment.CenterStart).padding(start = 6.dp),
                    ) {
                        Column(Modifier.padding(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            listOf(
                                DrawKind.TrendLine to "╱",
                                DrawKind.HLine to "─",
                                DrawKind.Rect to "▭",
                                DrawKind.LongPosition to "▲R",
                                DrawKind.ShortPosition to "▼R",
                                DrawKind.FixedRangeProfile to "VP",
                            ).forEach { (kind, glyph) ->
                                val active = model.tool == kind
                                Surface(
                                    color = if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant,
                                    shape = RoundedCornerShape(8.dp),
                                    modifier = Modifier.size(36.dp).clickable {
                                        model.tool = if (active) null else kind
                                        model.pendingPoints = emptyList()
                                    },
                                ) {
                                    Box(contentAlignment = Alignment.Center) {
                                        Text(glyph, style = MaterialTheme.typography.labelSmall, color = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface)
                                    }
                                }
                            }
                        }
                    }
                }
                // Slide-out DOM Scalp Ladder directly over the chart
                if (domLadderOpen && shown) {
                    val armedNow = session.state?.engine?.armed == true
                    DomLadderPanel(
                        symbol = model.symbol,
                        quote = session.quotes[model.symbol],
                        spec = model.spec,
                        positions = model.positions,
                        orders = model.orders,
                        defaultLots = tradeDefaults.forMarket(model.spec).lots,
                        armed = armedNow,
                        onPlaceLimitOrStop = { isBuy, px, lots ->
                            scope.launch {
                                val q = session.quotes[model.symbol]
                                val kind = when {
                                    isBuy && px < (q?.ask ?: px) -> "buy_limit"
                                    isBuy -> "buy_stop"
                                    px > (q?.bid ?: px) -> "sell_limit"
                                    else -> "sell_stop"
                                }
                                val at = Sizing.roundPrice(model.spec, px)
                                if (quickChangeUnread) { ticket = TicketPrefill(price = at, buy = isBuy); return@launch }
                                val ladder = tradeDefaults.forMarket(session.state?.specs?.get(model.symbol))
                                val plan = quickTradePlan((if (lots == ladder.lots) ladder else ladder.withLots(lots)).copy(mode = "lots"), session.state?.specs?.get(model.symbol), session.state?.equity ?: 0.0, at, isBuy, attachProtection)
                                if (plan.error != null) { onError(IllegalStateException("Not sent: ${plan.error}")); return@launch }
                                // A tap here sends at once, so the largest size there is goes by the ticket, which asks.
                                if (com.golddesk.mobile.data.OrderSize.isMost(plan.volume, model.spec) && !prefs.mostSizeOk(model.symbol, plan.volume)) { ticket = TicketPrefill(price = at, buy = isBuy); return@launch }
                                // The trader's rule wants a stop and none is set up: the ticket asks for it, at this price.
                                if (stopRule != null && plan.stop <= 0.0) { ticket = TicketPrefill(price = at, buy = isBuy); return@launch }
                                if (!SizeAsk.ok(session, model.symbol, plan.volume, oneTap = true)) return@launch
                                runCatching { session.client.placeByHand(CoreCommands.pending(model.symbol, kind, plan.volume, at, plan.stop, plan.target, comment = "dom")) }
                                    .onSuccess { r -> if (r.ok) onInfo("${kind.replace('_', ' ')} placed at ${String.format(Locale.UK, "%.${model.spec.digits}f", px)}") else onError(IllegalStateException(r.error)); session.refresh() }
                                    .onFailure(onError)
                            }
                        },
                        onFlattenSymbol = {
                            // Both sides go, merged or not, so it asks first and lists every ticket.
                            groupActions.close(model.positions.filter { it.symbol.equals(model.symbol, true) }.map { ManagedTrade.from(it) })
                        },
                        onCancelSymbolPending = {
                            scope.launch {
                                runCatching { session.client.ordersBatch("cancel_all_pending", symbol = model.symbol) }
                                    .onSuccess { onInfo("Cancelled pending ${marketName(model.symbol)} orders"); session.refresh() }
                                    .onFailure(onError)
                            }
                        },
                        onReverseLatest = {
                            model.positions.lastOrNull { it.symbol.equals(model.symbol, true) }?.let(::askReverse)
                        },
                        onClose = { domLadderOpen = false },
                        modifier = Modifier.align(Alignment.CenterEnd).padding(end = 6.dp),
                    )
                }
                // Quiet Live Structure & Profit-Protection Radar badge
                val radarSignals = remember(model.positions, model.markup, model.news, model.symbol, model.nowMs / 15_000L) {
                    com.golddesk.mobile.chart.ProfitRadar.analyze(model.positions, model.markup, model.news, model.spec, model.nowMs, model.symbol,
                        bid = model.bid, ask = model.ask)
                }
                val topRadar = radarSignals.firstOrNull { "${it.ticket}:${it.headline}" != dismissedRadarKey }
                if (topRadar != null && shown && model.bracketDraft == null && !model.replaySession.active) {
                    val pos = model.positions.firstOrNull { it.ticket == topRadar.ticket }
                    if (pos != null) {
                        ProfitRadarBanner(
                            signal = topRadar,
                            digits = model.spec.digits,
                            armed = session.state?.engine?.armed == true,
                            onTrailSwing = { stop -> askMoney("Move the stop?", "The stop on your ${if (pos.isBuy) "▲ buy" else "▼ sell"} of ${marketName(pos.symbol)} moves to ${String.format(Locale.UK, "%.${model.spec.digits}f", stop)}.", "Move stop") {
                                scope.launch {
                                    runCatching { session.client.mutate(CoreCommands.modifyPosition(pos.ticket, stop, pos.tp)) }
                                        .onSuccess { r ->
                                            if (r.ok) {
                                                dismissedRadarKey = "${topRadar.ticket}:${topRadar.headline}"
                                                onInfo("Stop moved to ${String.format(Locale.UK, "%.${model.spec.digits}f", stop)}")
                                            } else onError(IllegalStateException(r.error))
                                            session.refresh()
                                        }
                                        .onFailure(onError)
                                }
                            } },
                            onBankHalf = {
                                val vol = Sizing.roundVolume(model.spec, pos.volume / 2.0)
                                askMoney("Close half?", "Closes ${String.format(Locale.UK, "%.2f", vol)} of your ${String.format(Locale.UK, "%.2f", pos.volume)} lots of ${marketName(pos.symbol)} at market.", "Close half") { scope.launch {
                                    runCatching { session.client.mutate(CoreCommands.close(pos.ticket, vol)) }
                                        .onSuccess { r ->
                                            if (r.ok) {
                                                dismissedRadarKey = "${topRadar.ticket}:${topRadar.headline}"
                                                onInfo("Closed ${String.format(Locale.UK, "%.2f", vol)} lots")
                                            } else onError(IllegalStateException(r.error))
                                            session.refresh()
                                        }
                                        .onFailure(onError)
                                } }
                            },
                            onDismiss = { dismissedRadarKey = "${topRadar.ticket}:${topRadar.headline}" },
                            modifier = Modifier.align(Alignment.TopCenter).padding(top = 36.dp),
                        )
                    }
                }
                // Interactive Bar Replay Practice Deck
                if (model.replaySession.active && shown) {
                    BarReplayDeck(
                        replay = model.replaySession,
                        digits = model.spec.digits,
                        onUpdate = { next ->
                            model.replaySession = next
                            model.setBars(next.visibleBars)
                        },
                        onExit = {
                            val full = model.replaySession.bars
                            model.replaySession = com.golddesk.mobile.chart.BarReplaySession()
                            if (full.isNotEmpty()) model.setBars(full)
                        },
                        modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = timeAxisDp + 6.dp),
                    )
                }
                if (orderFlow.active && orderFlow.prefs.ladder) {
                    com.golddesk.mobile.orderflow.OrderFlowLadder(
                        orderFlow,
                        onRow = { ladderPick = it },
                        // On the left: the trades' labels and their X are on the right.
                        modifier = Modifier.align(Alignment.TopStart).padding(start = 8.dp, top = 8.dp),
                    )
                }
            }
        }
        if (orderFlow.active) {
            com.golddesk.mobile.orderflow.OrderFlowDeltaPane(model, orderFlow, Modifier.fillMaxWidth().height(84.dp))
        }

        // Open trades, on the chart. A strip you can pull up rather than a tab you
        // have to leave the chart for: while a trade is moving, what it is doing
        // and what the price is doing are one question, and putting them on two
        // screens makes you hold one of them in your head.
        val open = model.positions.filter { it.symbol == model.symbol }
        if (open.isNotEmpty() && !fullScreen) {
            val floating = open.sumOf { it.net }
            Column(
                Modifier.fillMaxWidth().padding(bottom = 4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Surface(
                    shape = MaterialTheme.shapes.large,
                    color = MaterialTheme.colorScheme.surfaceVariant,
                    tonalElevation = 4.dp,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp),
                ) {
                    Column(Modifier.padding(horizontal = 12.dp, vertical = 6.dp)) {
                        Row(
                            Modifier.fillMaxWidth().clickable { tradesExpanded = !tradesExpanded },
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                if (tradesExpanded) Icons.Filled.KeyboardArrowDown else Icons.Filled.KeyboardArrowUp,
                                contentDescription = if (tradesExpanded) "Hide trades" else "Show trades",
                            )
                            Spacer(Modifier.width(6.dp))
                            Text(
                                "${open.size} open",
                                style = MaterialTheme.typography.labelLarge,
                                modifier = Modifier.weight(1f),
                            )
                            Text(
                                String.format(Locale.UK, "%+.2f", floating),
                                style = MaterialTheme.typography.titleMedium,
                                color = if (floating >= 0) ProfitGreen else LossRed,
                            )
                        }
                        if (tradesExpanded) {
                            for (p in open) {
                                HorizontalDivider(Modifier.padding(vertical = 4.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.25f))
                                Row(
                                    Modifier.fillMaxWidth().clickable {
                                        // Its levels light up on the chart, and the same
                                        // controls open as tapping its line, as in MT5.
                                        model.selectedTicket = p.ticket
                                        lineMenu = TradeLine(p.ticket, isOrder = false, role = "entry", price = p.priceOpen, isBuy = p.isBuy, volume = p.volume)
                                    },
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Column(Modifier.weight(1f)) {
                                        Text(
                                            (if (p.isBuy) "Buy " else "Sell ") + String.format(Locale.UK, "%.2f", p.volume) +
                                                " @ " + String.format(Locale.UK, "%.${model.spec.digits}f", p.priceOpen),
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = if (p.isBuy) ProfitGreen else LossRed,
                                        )
                                        Text(
                                            buildString {
                                                append(if (p.sl > 0) String.format(Locale.UK, "Stop %.${model.spec.digits}f", p.sl) else "no stop")
                                                append("   ")
                                                append(if (p.tp > 0) String.format(Locale.UK, "Target %.${model.spec.digits}f", p.tp) else "no target")
                                            },
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                    Text(
                                        String.format(Locale.UK, "%+.2f", p.net),
                                        style = MaterialTheme.typography.titleMedium,
                                        color = if (p.net >= 0) ProfitGreen else LossRed,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
        if (orderBarPosition == "bottom") tradeBar()
    }

    // Everything about the chart that is not the chart: studies, automatic
    // analysis, lines, the view, drawing, sharing, order flow and the trade
    // presets. One sheet, one title, a tab per job.
    toolsTab?.let { current ->
        ModalBottomSheet(onDismissRequest = { toolsTab = null; studyTarget = null }) {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp)) {
                Text(when (current) { "Studies" -> "Add to the chart"; "Draw" -> "Draw on the chart"; "Trade" -> "Place an order"; else -> "Chart view" }, style = MaterialTheme.typography.titleLarge)
                WorkspaceTabs(current, listOf("Studies", "View", "Draw", "Trade")) { toolsTab = it }
                when (current) {
                    "Studies" -> {
                        if (studyTarget == null) MyScripts(activePineScripts, parts, prefs, onOpenPineStudio?.let { open -> { toolsTab = null; open(null) } }, onOpenMarketplace?.let { open -> { toolsTab = null; open() } }, onInfo)
                        ChartLayersSheet(model = model, prefs = prefs,
                            onPlace = { place ->
                                if (place.box == null) saveBox(place.id, ChartBox.first(model.studyBoxes.size))
                                model.tool = null; model.crosshair = null; model.crosshairAnchor = null
                                model.selectedBox = place.id; toolsTab = null; model.touch()
                            },
                            onDone = { toolsTab = null; drawingEditorId = model.selectedId }, onPastTrades = { pastOn = it },
                            onNewsChanged = { newsTrigger++ },
                            openSettings = studyTarget, onSettingsClosed = { studyTarget = null })
                        androidx.compose.runtime.CompositionLocalProvider(LocalSettingsPage provides SettingsIndex.page("Studies")) {
                        Row(Modifier.fillMaxWidth().settingSpot("Compare with").heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text("Compare with", style = MaterialTheme.typography.bodyLarge)
                                Text(
                                    if (compareFailed) "No prices for $compareSymbol right now." else "Both start level at the left edge",
                                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            var compareMenu by remember { mutableStateOf(false) }
                            Box {
                                TextButton(onClick = { compareMenu = true }, modifier = Modifier.heightIn(min = MinTap)) {
                                    Text(compareSymbol ?: "No other market"); Icon(Icons.Filled.ArrowDropDown, "Choose a market to compare with")
                                }
                                DropdownMenu(expanded = compareMenu, onDismissRequest = { compareMenu = false }) {
                                    for (s in listOf<String?>(null) + symbols.filter { it != model.symbol }) DropdownMenuItem(
                                        text = { Text((if (s == compareSymbol) "✓ " else "") + (s ?: "No other market")) },
                                        onClick = { compareMenu = false; compareSymbol = s; prefs.chartCompare = s.orEmpty() },
                                    )
                                }
                            }
                        }
                        }
                    }
                    "View" -> SettingsSearch(SettingsIndex.page("Chart settings"), onLeave = { toolsTab = null }) {
                        ChartControls(
                            model,
                            onStyle = { prefs.lineChart = it },
                            onInspect = { toolsTab = null },
                            onOpenPineStudio = onOpenPineStudio?.let { open -> { open(null) } },
                            onTogglePineScript = { id -> com.golddesk.mobile.chart.PineChartBus.toggle(id, prefs) },
                            onRemovePineScript = { id -> com.golddesk.mobile.chart.PineChartBus.remove(id, prefs) },
                        )
                        // Pinch and scroll set how many candles show; this is the
                        // exact number, for when you want one.
                        Row(Modifier.fillMaxWidth().settingSpot("Candles shown").heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
                            Text("Candles shown", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                            var countMenu by remember { mutableStateOf(false) }
                            Box {
                                val showing = model.state.barsVisible.toInt()
                                TextButton(onClick = { countMenu = true }, modifier = Modifier.heightIn(min = MinTap)) {
                                    Text("$showing"); Icon(Icons.Filled.ArrowDropDown, "Choose how many candles show")
                                }
                                DropdownMenu(expanded = countMenu, onDismissRequest = { countMenu = false }) {
                                    for (n in listOf(30, 50, 100, 200)) DropdownMenuItem(
                                        text = { Text((if (kotlin.math.abs(showing - n) <= 1) "✓ " else "") + "$n candles") },
                                        onClick = {
                                            countMenu = false
                                            val following = model.state.isFollowing
                                            model.state.zoom((model.state.barsVisible / n).toFloat(), model.state.plotWidth)
                                            if (following) model.state.snapToLatest()
                                            if (model.state.needsOlder()) loadOlder()
                                            model.touch()
                                        },
                                    )
                                }
                            }
                        }
                        SettingsLink("Layout", "Buy and Sell bar, one to four charts, and what shows on the chart", onClick = { toolsTab = null; parts.layoutOpen = true })
                        SettingsLink("Market data", "Sales, profit, price check and news for this market", onClick = { toolsTab = null; infoOpen = true })
                        SettingsLink("Saved views", "Save this chart, or open one you saved on any of your apps", onClick = { toolsTab = null; savedViewsOpen = true })
                        SettingsLink("Ask your computer's AI", "Use the AI on your own computer with this chart", onClick = {
                            val hub = alertHub()
                            if (hub == null) onInfo("Sign in under Account first") else { toolsTab = null; computerChat = hub }
                        })
                        // Only where the brand shares charts and you are signed in to it.
                        if (shareGate?.anything == true) {
                            SettingsLink("Shared charts", "Lines and levels shared with your community", onClick = { toolsTab = null; sharingOpen = true })
                        }
                        if (orderFlow.eligible) {
                            SettingsLink("Order flow", if (orderFlow.prefs.show) "Shown on this chart" else "Off on this chart", onClick = { toolsTab = null; orderFlowSettingsOpen = true })
                        }
                        val brokerTime = model.nowMs / 1000 + model.serverOffsetSeconds
                        KeyValue("Broker time", String.format(Locale.UK, "%02d:%02d", (brokerTime % 86_400) / 3600, (brokerTime % 3600) / 60))
                        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.settingSpot("Keep screen awake on chart").padding(top = 6.dp)) {
                            Column(Modifier.weight(1f)) {
                                Text("Keep screen awake on chart", style = MaterialTheme.typography.bodyMedium)
                                Text("Prevents the phone display from dimming while watching live price action", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Switch(checked = keepScreenOn, onCheckedChange = { keepScreenOn = it })
                        }
                        SectionTitle("Touch controls")
                        Hint("Drag to pan · pinch to zoom · drag past the left edge for earlier candles · hold and drag to inspect a candle.")
                        Hint("Drag the price axis to scale it. Tap a drawing to edit; drag it to move. Tap empty space for the quick panel.")
                    }
                    "Draw" -> {
                        Hint("Pick a tool, then tap the chart: ${DrawWords.TAPS}")
                        // Three to a row, each with its own shape, so a tool is found by eye.
                        for (row in DrawKind.entries.chunked(3)) Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for (kind in row) DrawTile(kind, chosen = model.tool == kind, modifier = Modifier.weight(1f)) {
                                model.tool = kind; model.pendingPoints = emptyList(); model.selectedId = null; toolsTab = null
                            }
                            repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
                        }
                        Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            FilterChip(selected = model.magnet, onClick = { model.magnet = !model.magnet }, label = { Text((if (model.magnet) "✓ " else "") + "Snap to candle prices") }, modifier = Modifier.heightIn(min = MinTap))
                            FilterChip(selected = model.favoriteDockOpen, onClick = { model.favoriteDockOpen = !model.favoriteDockOpen }, label = { Text((if (model.favoriteDockOpen) "✓ " else "") + "Pinned dock") }, modifier = Modifier.heightIn(min = MinTap))
                            if (model.tool != null) TextButton(onClick = { model.tool = null; model.pendingPoints = emptyList(); toolsTab = null }, modifier = Modifier.heightIn(min = MinTap)) { Text("Stop drawing") }
                        }
                        var sureClear by remember { mutableStateOf(false) }
                        TextButton(enabled = model.drawings.isNotEmpty(), onClick = {
                            if (!sureClear) { sureClear = true; return@TextButton }
                            val ids = model.drawings.map { it.id }
                            model.drawings = emptyList(); model.selectedId = null; toolsTab = null
                            ids.forEach { id -> sharedCharts?.localDeleted(model.symbol, id) }
                            scope.launch {
                                ids.forEach { id -> runCatching { session.client.deleteDrawing(id) }.onFailure(onError) }
                                drawingsChanged++
                            }
                        }) { Text(if (sureClear) "Tap again to delete every drawing" else "Clear drawings", color = LossRed) }
                    }
                    "Trade" -> {
                        // TradingView's order panel: the kind of order first, then Sell and
                        // Buy with the live prices; either opens the ticket ready for it.
                        var kind by remember { mutableStateOf(0) }
                        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            ORDER_KINDS.forEachIndexed { i, (title, _, _) ->
                                FilterChip(selected = kind == i, onClick = { kind = i }, label = { Text(title, maxLines = 1, softWrap = false) })
                            }
                        }
                        val (_, line, type) = ORDER_KINDS[kind]
                        Hint(line)
                        val quote = session.quotes[model.symbol]
                        val digits = session.state?.specs?.get(model.symbol)?.digits ?: model.spec.digits
                        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            SideButton(false, quote?.bid ?: 0.0, digits, Modifier.weight(1f)) { toolsTab = null; ticket = TicketPrefill(buy = false, type = type) }
                            SideButton(true, quote?.ask ?: 0.0, digits, Modifier.weight(1f)) { toolsTab = null; ticket = TicketPrefill(buy = true, type = type) }
                        }
                        if (quote != null && quote.ask > quote.bid && quote.bid > 0) Text(
                            "Spread " + String.format(Locale.UK, "%.${digits}f", quote.ask - quote.bid), style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.fillMaxWidth(), textAlign = TextAlign.Center,
                        )
                        SettingsLink("DOM scalp ladder", if (domLadderOpen) "Open on this chart" else "1-tap Bid/Ask limit ladder over the candles", onClick = { toolsTab = null; domLadderOpen = !domLadderOpen })
                        SettingsLink("One-tap size, stop and target", "What a tap on Sell or Buy sends", onClick = { toolsTab = null; showTradeSettings = true })
                        SettingsLink("Positions on this chart", "Move a stop or close from a list", onClick = { toolsTab = null; sheetOpen = true })
                        SettingsLink("Layout", "Where Sell and Buy sit, or hide them", onClick = { toolsTab = null; parts.layoutOpen = true })
                    }
                }
            }
        }
    }
    ChartPartsSheets(model, parts, session, stopRule, charts = split.panes.size, onCharts = { split = split.withCount(it, symbols) },
        onEqualHeights = { split = split.equalHeights() }, onFullTicket = { ticket = TicketPrefill(buy = true, type = "limit") })
    if (addMarketOpen) AddMarketSheet(
        all = session.state?.specs?.keys.orEmpty().filter { !markets.restricted || markets.allows(it) },
        shown = symbols, labelOf = { markets.label(it) },
        onAdd = { sym ->
            addMarketOpen = false
            saveMarketEdits(com.golddesk.mobile.data.MyMarkets.add(marketEdits, defaultSymbols, sym))
            model.symbol = sym
            onInfo("${markets.label(sym)} added to your markets")
        },
        onDismiss = { addMarketOpen = false },
    )
    if (editMarketsOpen) EditMarketsSheet(
        list = symbols, labelOf = { markets.label(it) },
        whyKeep = { sym ->
            if (marketSettings == null) "Checking your strategies first. Try again in a moment." else
            com.golddesk.mobile.data.MyMarkets.whyKeep(sym, symbols, session.state?.positions.orEmpty(), session.state?.orders.orEmpty(), marketSettings) { markets.label(it) }
        },
        onRemove = { sym ->
            val next = com.golddesk.mobile.data.MyMarkets.remove(marketEdits, defaultSymbols, sym)
            saveMarketEdits(next)
            if (model.symbol == sym) com.golddesk.mobile.data.MyMarkets.list(defaultSymbols, next).firstOrNull()?.let { model.symbol = it }
            onInfo("${markets.label(sym)} removed from your markets")
        },
        onAdd = { editMarketsOpen = false; addMarketOpen = true },
        onDismiss = { editMarketsOpen = false },
    )
    if (tfPickerOpen) TimeframePickerSheet(
        current = model.timeframe,
        favourites = favouriteTfs,
        onPick = { tfPickerOpen = false; model.timeframe = it },
        onToggleFavourite = { tf ->
            favouriteTfs = com.golddesk.mobile.chart.Timeframes.toggle(favouriteTfs, tf)
            prefs.chartFavouriteTimeframes = favouriteTfs
        },
        onMoveFavourite = { tf, by ->
            favouriteTfs = com.golddesk.mobile.chart.Timeframes.move(favouriteTfs, tf, by)
            prefs.chartFavouriteTimeframes = favouriteTfs
        },
        custom = customTfs,
        onAddCustom = { typed ->
            val next = com.golddesk.mobile.chart.Timeframes.addCustom(customTfs, typed)
            if (next != null) { customTfs = next; prefs.chartCustomTimeframes = next }
            com.golddesk.mobile.chart.Timeframes.canonical(typed)
        },
        onRemoveCustom = { tf ->
            customTfs = customTfs - tf; prefs.chartCustomTimeframes = customTfs
            if (tf in favouriteTfs) { favouriteTfs = favouriteTfs - tf; prefs.chartFavouriteTimeframes = favouriteTfs }
        },
        onDismiss = { tfPickerOpen = false },
    )

    val selectedDrawing = model.drawings.firstOrNull { it.id == drawingEditorId }
    if (selectedDrawing != null) {
        ModalBottomSheet(onDismissRequest = { drawingEditorId = null }) {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp)) {
                DrawingEditor(
                    drawing = selectedDrawing,
                    currentTimeframe = model.timeframe,
                    onChange = { d -> model.drawings = model.drawings.map { if (it.id == d.id) d else it }; persist(d) },
                    onDelete = {
                        model.drawings = model.drawings.filter { it.id != selectedDrawing.id }
                        model.selectedId = null; drawingEditorId = null
                        sharedCharts?.localDeleted(selectedDrawing.symbol, selectedDrawing.id)
                        labelFor(selectedDrawing, false)
                        scope.launch { runCatching { session.client.deleteDrawing(selectedDrawing.id) }; drawingsChanged++ }
                    },
                    onKeepLabel = if (selectedDrawing.kind == DrawKind.TrendLine || selectedDrawing.kind == DrawKind.Ray) ({ labelFor(selectedDrawing, true); onInfo("Line feedback saved") }) else null,
                    share = drawingShare(sharedCharts, selectedDrawing),
                )
                // 1-tap Execute from drawn Long / Short R:R box (launches visual Ghost Bracket HUD)
                if ((selectedDrawing.kind == DrawKind.LongPosition || selectedDrawing.kind == DrawKind.ShortPosition) && selectedDrawing.points.size >= 3) {
                    val isBuy = selectedDrawing.kind == DrawKind.LongPosition
                    val entryPx = selectedDrawing.points[0].price
                    val slPx = selectedDrawing.points[1].price
                    val tpPx = selectedDrawing.points[2].price
                    Spacer(Modifier.height(10.dp))
                    Button(
                        modifier = Modifier.fillMaxWidth(),
                        onClick = {
                            model.bracketDraft = com.golddesk.mobile.chart.BracketDraft(
                                isBuy = isBuy,
                                entry = entryPx,
                                sl = slPx,
                                tp1 = tpPx,
                                riskPct = model.riskPercent,
                            )
                            drawingEditorId = null
                            model.touch()
                        },
                    ) { Text(if (isBuy) "Place Buy trade from this R:R box" else "Place Sell trade from this R:R box") }
                }
                // 1-tap Smart Alert on selected trendline / ray / zone (backed by gd-alerts)
                if (selectedDrawing.kind in setOf(DrawKind.TrendLine, DrawKind.Ray, DrawKind.Rect, DrawKind.HLine, DrawKind.HRay) && selectedDrawing.points.isNotEmpty()) {
                    Spacer(Modifier.height(8.dp))
                    OutlinedButton(
                        modifier = Modifier.fillMaxWidth(),
                        onClick = {
                            val triggerObj = when (selectedDrawing.kind) {
                                DrawKind.TrendLine, DrawKind.Ray -> if (selectedDrawing.points.size >= 2) {
                                    kotlinx.serialization.json.buildJsonObject {
                                        put("kind", kotlinx.serialization.json.JsonPrimitive("trendline_cross"))
                                        put("t1", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.points[0].time))
                                        put("p1", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.points[0].price))
                                        put("t2", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.points[1].time))
                                        put("p2", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.points[1].price))
                                        put("extend_right", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.kind == DrawKind.Ray))
                                        put("direction", kotlinx.serialization.json.JsonPrimitive("either"))
                                    }
                                } else null
                                DrawKind.Rect -> if (selectedDrawing.points.size >= 2) {
                                    val lo = minOf(selectedDrawing.points[0].price, selectedDrawing.points[1].price)
                                    val hi = maxOf(selectedDrawing.points[0].price, selectedDrawing.points[1].price)
                                    kotlinx.serialization.json.buildJsonObject {
                                        put("kind", kotlinx.serialization.json.JsonPrimitive("zone_touch"))
                                        put("lo", kotlinx.serialization.json.JsonPrimitive(lo))
                                        put("hi", kotlinx.serialization.json.JsonPrimitive(hi))
                                        put("label", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.text.ifBlank { "Zone" }))
                                    }
                                } else null
                                else -> kotlinx.serialization.json.buildJsonObject {
                                    put("kind", kotlinx.serialization.json.JsonPrimitive("price_cross"))
                                    put("level", kotlinx.serialization.json.JsonPrimitive(selectedDrawing.points[0].price))
                                    put("direction", kotlinx.serialization.json.JsonPrimitive("either"))
                                }
                            }
                            if (triggerObj != null) {
                                scope.launch {
                                    runCatching {
                                        session.client.upsertSmartAlert(
                                            com.golddesk.mobile.data.SmartAlertDto(
                                                id = "draw-${selectedDrawing.id}",
                                                symbol = model.symbol,
                                                timeframe = model.timeframe,
                                                trigger = triggerObj,
                                                oneShot = true,
                                                note = selectedDrawing.kind.label,
                                            ),
                                        )
                                    }.onSuccess {
                                        onInfo("Smart alert active on ${selectedDrawing.kind.label}")
                                        drawingEditorId = null
                                    }.onFailure(onError)
                                }
                            }
                        },
                    ) { Text("Alert me when price crosses this ${selectedDrawing.kind.label.lowercase()}") }
                }
            }
        }
    }

    computerChat?.let { hub ->
        val offered = model.studyCatalogue.filter { it.listed }.associate { it.key to it.name }
        ComputerChatSheet(
            client = hub,
            studies = offered,
            symbols = (symbols + session.state?.specs?.keys.orEmpty()).distinct().filter { !markets.restricted || it in symbols },
            price = { symbol, v -> String.format(Locale.UK, "%.${session.state?.specs?.get(symbol)?.digits ?: model.spec.digits}f", v) },
            context = {
                val s = model.series
                val bars = (maxOf(0, s.size - 200) until s.size).map { i -> s.bar(i).let { b -> doubleArrayOf(b.time.toDouble(), b.open, b.high, b.low, b.close, b.volume.toDouble()) } }
                com.golddesk.mobile.hub.Suggestions.context(model.symbol, model.timeframe, model.replaySession.active, bars, offered, model.activeRustStudies)
            },
            onSuggestion = { s ->
                fun draw(d: Drawing) {
                    if (d.symbol == model.symbol) model.drawings = model.drawings + d
                    persist(d)
                    onInfo("Drawn on ${d.symbol}")
                }
                when (s) {
                    is com.golddesk.mobile.hub.Suggestion.Study -> {
                        if (s.key in com.golddesk.mobile.chart.StudyDrawing.PANE_KINDS) {
                            if (model.subCharts.none { it.kind == s.key }) { model.subCharts = model.subCharts + SubChart(s.key); prefs.subCharts = SubChart.serialise(model.subCharts) }
                        } else { model.activeRustStudies = model.activeRustStudies + s.key; prefs.rustStudies = model.activeRustStudies }
                        model.touch()
                        onInfo("${s.name} added")
                    }
                    is com.golddesk.mobile.hub.Suggestion.Chart -> { model.symbol = s.symbol; model.timeframe = s.timeframe; onInfo("Showing ${s.symbol} on ${s.timeframe}") }
                    is com.golddesk.mobile.hub.Suggestion.Level ->
                        draw(Drawing(symbol = s.symbol, kind = DrawKind.HLine, points = listOf(Pt(System.currentTimeMillis() / 1000, s.price)), text = s.label))
                    is com.golddesk.mobile.hub.Suggestion.Shape -> {
                        val now = System.currentTimeMillis() / 1000
                        draw(Drawing(
                            symbol = s.symbol, kind = if (s.zone) DrawKind.Rect else DrawKind.TrendLine, text = s.label,
                            points = listOf(Pt(s.time ?: (now - 86_400), s.price), Pt(s.time2 ?: now, s.price2)),
                        ))
                    }
                    is com.golddesk.mobile.hub.Suggestion.Alert ->
                        if (assistantNav == null) onInfo("Open Alerts to add it") else { computerChat = null; assistantNav.alert(AssistantAction.SetAlert(s.symbol, s.price, null)) }
                    is com.golddesk.mobile.hub.Suggestion.Order -> {
                        computerChat = null
                        // The ticket, never an order: size is left to the trader.
                        pendingTicket = s.symbol to TicketPrefill(price = s.entry, buy = s.buy, assistant = true, sl = s.stop, tp = s.target)
                    }
                    is com.golddesk.mobile.hub.Suggestion.PineScript -> {
                        val stubOverlay = com.golddesk.mobile.chart.PineChartOverlay(title = s.title, overlay = s.overlay)
                        com.golddesk.mobile.chart.PineChartBus.apply(
                            title = s.title,
                            source = s.source,
                            inputsJson = "{}",
                            overlay = stubOverlay,
                            prefs = prefs,
                        )
                        scope.launch { runCatching { com.golddesk.mobile.hub.ChartWorkspaceSync.sync(workspaceCtx, prefs) } }
                        computerChat = null
                        onInfo("Added \"${s.title}\" to the chart.")
                    }
                }
            },
            onDismiss = { computerChat = null },
        )
    }

    if (savedViewsOpen) {
        SavedViewsSheet(
            model = model,
            prefs = prefs,
            syncChart = { syncWorkspace() },
            onSymbolTimeframe = { market, tf ->
                // The view holds the market; the chart needs this broker's name for it.
                val key = { s: String -> com.golddesk.mobile.hub.ChartWorkspaceMerge.marketKey(s) }
                if (key(model.symbol) != key(market)) model.symbol = symbols.firstOrNull { key(it) == key(market) } ?: market
                model.timeframe = tf
            },
            onRestore = { lines ->
                val symbol = model.symbol
                scope.launch {
                    runCatching {
                        val here = session.client.drawings(symbol).map { it.id }.toSet()
                        for (d in lines.mapNotNull { com.golddesk.mobile.hub.ChartWorkspaceMerge.decode(it, symbol) }) {
                            if (d.id !in here) session.client.putDrawing(d.toCore())
                        }
                        val read = session.client.drawings(symbol).map { Drawing.fromCore(it) }
                        if (model.symbol == symbol) model.drawings = read
                    }.onFailure(onError)
                }
            },
            onDismiss = { savedViewsOpen = false },
            onInfo = onInfo,
        )
    }

    if (sharingOpen && sharedCharts != null) {
        ChartSharingSheet(
            charts = sharedCharts,
            model = model,
            marketLabel = markets.label(model.symbol),
            // A copy kept as my own: added to this chart and saved like any line I draw.
            onAdopt = { lines ->
                // Under this chart's own name for the market: the hub keeps it in upper case.
                val here = lines.map { it.copy(symbol = model.symbol) }
                if (here.isNotEmpty()) model.drawings = model.drawings + here
                here.forEach { persist(it) }
            },
            onDismiss = { sharingOpen = false },
            onInfo = onInfo,
        )
    }

    GroupDialogs(groupActions, session.state?.let { MobileAccount.from(it) })

    if (sheetOpen) {
        ModalBottomSheet(onDismissRequest = { sheetOpen = false }) {
            PositionsSheet(model, session, groupActions, onError, onInfo) { sheetOpen = false }
        }
    }

    tagCloseAsk?.let { line ->
        val pos = if (line.isOrder) null else model.positions.firstOrNull { it.ticket == line.ticket }
        val ord = if (line.isOrder) model.orders.firstOrNull { it.ticket == line.ticket } else null
        if (pos == null && ord == null) { tagCloseAsk = null; return@let }
        val what = if (pos != null) TradeTags.positionTagText(pos.isBuy, pos.volume, pos.net, session.state?.currency)
            else TradeTags.pendingTagText(ord!!.kind, ord.isBuy, ord.volume)
        AlertDialog(
            onDismissRequest = { tagCloseAsk = null },
            title = { Text(if (pos != null) "Close this position?" else "Cancel this order?") },
            text = { Text("${model.symbol} $what") },
            confirmButton = {
                TextButton(onClick = {
                    tagCloseAsk = null
                    if (model.selectedTicket == line.ticket) model.selectedTicket = null
                    val cmd = if (pos != null) CoreCommands.close(pos.ticket) else CoreCommands.cancel(ord!!.ticket)
                    val done = if (pos != null) "Position closed" else "Order cancelled"
                    scope.launch {
                        runCatching { session.client.mutate(cmd) }
                            .onSuccess { r -> if (r.ok) onInfo(done) else onError(IllegalStateException(r.error)); session.refresh() }
                            .onFailure(onError)
                    }
                }) { Text(if (pos != null) "Close position" else "Cancel order", color = LossRed) }
            },
            dismissButton = { TextButton(onClick = { tagCloseAsk = null }) { Text("Keep") } },
        )
    }
    // A partial line, pressed: the way to remove it (dragging moves it).
    partialMenu?.let { line ->
        val priceText = String.format(Locale.UK, "%.${model.spec.digits}f", line.price)
        AlertDialog(
            onDismissRequest = { partialMenu = null },
            title = { Text(line.label + " at " + priceText) },
            text = { Text("Drag the line to move it. " + com.golddesk.mobile.chart.PartialLines.NOTE) },
            confirmButton = { TextButton(onClick = { partialMenu = null; removePartial(line) }) { Text("Remove this partial") } },
            dismissButton = { TextButton(onClick = { partialMenu = null }) { Text("Keep") } },
        )
    }
    // "Take part here": pick the trade, the share and whether the stop follows to the entry; saved with the trade's other points.
    takePartAt?.let { atPrice ->
        val targets = model.positions.filter { it.symbol == model.symbol }.map {
            PartTarget(it.ticket, false, it.isBuy, it.priceOpen, it.volume, (if (it.isBuy) "Buy " else "Sell ") + String.format(Locale.UK, "%.2f lots at %.${model.spec.digits}f", it.volume, it.priceOpen))
        } + model.orders.filter { it.symbol == model.symbol }.map {
            PartTarget(it.ticket, true, it.isBuy, it.price, it.volume, it.kind.replace('_', ' ').replaceFirstChar { c -> c.uppercase() } + String.format(Locale.UK, " %.2f lots at %.${model.spec.digits}f", it.volume, it.price))
        }
        fun openOf(t: PartTarget) = com.golddesk.mobile.chart.PartialLines.ordered(partialPlanOf(t.ticket, t.isOrder)?.points.orEmpty().filter { !it.done }, t.entry)
        TakePartSheet(
            targets = targets, price = atPrice, digits = model.spec.digits,
            problem = { t, pct ->
                when (val r = com.golddesk.mobile.chart.PartialLines.add(openOf(t), atPrice, pct, t.buy, t.entry, model.spec.tickSize)) {
                    is com.golddesk.mobile.chart.PartialEdit.Refused -> r.reason
                    is com.golddesk.mobile.chart.PartialEdit.Ok -> com.golddesk.mobile.data.PartialWords.problem(t.buy, t.entry, r.points, t.volume, model.spec)
                }
            },
            breakevenOf = { t -> partialPlanOf(t.ticket, t.isOrder)?.breakevenAfterFirst ?: true },
            onSave = { t, pct, breakeven ->
                takePartAt = null
                val r = com.golddesk.mobile.chart.PartialLines.add(openOf(t), atPrice, pct, t.buy, t.entry, model.spec.tickSize)
                if (r is com.golddesk.mobile.chart.PartialEdit.Ok) scope.launch {
                    try {
                        session.client.putTradePartials(t.ticket, com.golddesk.mobile.data.PartialPointsRequest(r.points, breakeven), t.isOrder)
                        onInfo("Partial added: " + String.format(Locale.UK, "%.0f%% at %.${model.spec.digits}f", pct, atPrice))
                    } catch (e: CancellationException) { throw e }
                    catch (e: Exception) { onError(e) }
                    partialReload++
                } else if (r is com.golddesk.mobile.chart.PartialEdit.Refused) onError(IllegalStateException(r.reason))
            },
            onDismiss = { takePartAt = null },
        )
    }

    // Tapping a position's line on the chart opens the same controls MT5 gives
    // you from the Trade tab, without leaving the chart.
    lineMenu?.let { line ->
        TradeLineSheet(
            line = line, model = model, session = session,
            onDismiss = { lineMenu = null },
            onModify = { lineMenu = null; ticket = null },
            onError = onError, onInfo = onInfo,
        )
    }

    if (showTradeSettings) {
        ModalBottomSheet(onDismissRequest = { showTradeSettings = false }) {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp)) {
                QuickTradeSettings(prefs, model.symbol, label = markets.label(model.symbol), spec = session.state?.specs?.get(model.symbol)) {
                    tradeDefaults = prefs.quickTrade(model.symbol); parts.oneClick = prefs.oneClick
                    attachProtection = prefs.quickTradeProtection; quickChangeUnread = prefs.quickTradeChangeUnread; showTradeSettings = false
                }
            }
        }
    }
    // A ladder row tapped: where that is on the broker's prices, then the usual ticket.
    ladderPick?.let { units ->
        ModalBottomSheet(onDismissRequest = { ladderPick = null }) {
            val quoteLive = model.bid > 0 && model.ask >= model.bid && model.quoteMs > 0 &&
                model.nowMs - model.quoteMs in -5_000L..30_000L
            com.golddesk.mobile.orderflow.LadderOrderPanel(
                units = units,
                of = orderFlow,
                brokerDigits = session.state?.specs?.get(model.symbol)?.digits ?: model.spec.digits,
                quoteLive = quoteLive,
                onOrder = { buy, price -> ladderPick = null; ticket = TicketPrefill(price = price, buy = buy) },
                onCancel = { ladderPick = null },
            )
        }
    }
    if (orderFlowSettingsOpen) {
        ModalBottomSheet(onDismissRequest = { orderFlowSettingsOpen = false }) {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
                com.golddesk.mobile.orderflow.OrderFlowSettingsSheet(orderFlow)
            }
        }
    }
    if (localAiOpen) {
        val chartBars = remember(model.symbol, model.timeframe, model.series.version) {
            val n = model.series.size
            val start = (n - 240).coerceAtLeast(0)
            (start until n).map { i ->
                val b = model.series.bar(i)
                com.golddesk.mobile.engine.EdgeAiEngine.BarInput(
                    time = b.time,
                    open = b.open,
                    high = b.high,
                    low = b.low,
                    close = b.close,
                    volume = b.volume.toDouble(),
                )
            }
        }
        fun applyAiActions(actions: List<com.golddesk.mobile.engine.EdgeAiEngine.ChartAction>) {
            if (actions.isEmpty()) return
            val plan = planAiLines(model.drawings, model.symbol, actions, System.currentTimeMillis())
            val drawn = plan.added.size
            val clearedOnly = drawn == 0
            model.drawings = model.drawings.filterNot { it in plan.removed } + plan.added
            for (d in plan.removed) sharedCharts?.localDeleted(d.symbol, d.id)
            // One after the other, and the chart is read again only once all of it is saved.
            scope.launch {
                for (d in plan.removed) runCatching { session.client.deleteDrawing(d.id) }
                for (d in plan.added) runCatching { session.client.putDrawing(d.toCore()) }.onFailure(onError)
                drawingsChanged++
            }
            model.touch()
            if (drawn > 0) onInfo("AI drew $drawn line${if (drawn == 1) "" else "s"} on ${markets.label(model.symbol)}")
            else if (clearedOnly) onInfo("Cleared AI lines on ${markets.label(model.symbol)}")
        }
        ChartLocalAiSheet(
            symbol = model.symbol,
            timeframe = model.timeframe,
            bars = chartBars,
            digits = model.spec.digits,
            equity = session.state?.equity,
            freeMargin = session.state?.marginFree,
            priceAgeMs = { if (model.quoteMs > 0) (System.currentTimeMillis() - model.quoteMs).coerceAtLeast(0L) else null },
            account = { session.state },
            ranges = { session.client.priceRange(model.symbol) },
            initialPrompt = localAiPrompt,
            spokenStart = localAiSpoken,
            onChartActions = ::applyAiActions,
            sizeCard = {
                SizeCard(
                    session, model.symbol,
                    // Only a percentage they chose to trade by. The other quick-trade modes keep a preset nobody set.
                    savedRiskPct = tradeDefaults.riskPct.takeIf { tradeDefaults.mode == "percent" },
                    onUse = { buy, lots, stopPips ->
                        localAiOpen = false; localAiPrompt = null; localAiSpoken = false
                        ticket = TicketPrefill(buy = buy, type = "market", assistant = true, lots = lots, slPips = stopPips)
                    },
                )
            },
            onDismiss = {
                localAiOpen = false
                localAiPrompt = null
                localAiSpoken = false
            },
        )
    }
    if (footprintOpen) com.golddesk.mobile.orderflow.BarInspectorSheet(model, orderFlow, onDismiss = { footprintOpen = false })
    if (assistantOpen && assistantNav != null) AssistantSheet(
        session, prefs,
        AssistantHost(assistantNav, onChart = { a, w -> runAssistant(a, w) }, onTicket = { sym, pf -> pendingTicket = sym to pf }),
        onDismiss = { assistantOpen = false },
    )
    val t = ticket
    if (t != null) {
        ModalBottomSheet(onDismissRequest = { ticket = null }, sheetState = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
            // It scrolls itself, above its own buttons.
            Column(Modifier.fillMaxWidth()) {
                TicketSheet(session = session, symbol = model.symbol, prefill = t, defaults = tradeDefaults, presetStops = attachProtection, onRiskPctChanged = { prefs.riskPct = it }, onDone = { ticket = null }, onError = onError, onInfo = onInfo)
            }
        }
    }
}

internal class AiLinePlan(val removed: List<Drawing>, val added: List<Drawing>)

/**
 * What the AI's answer changes on this chart. Saved drawings are told apart by
 * id alone, across every market, so each new line gets an id of its own: a
 * fixed one would move another market's line here, and a redraw could be
 * deleted by the clearing before it. The lines stay off a shared chart until
 * the user shares them.
 */
internal fun planAiLines(
    current: List<Drawing>,
    symbol: String,
    actions: List<com.golddesk.mobile.engine.EdgeAiEngine.ChartAction>,
    nowMs: Long,
): AiLinePlan {
    val clears = actions.any { it is com.golddesk.mobile.engine.EdgeAiEngine.ChartAction.ClearAiDrawings }
    val removed = if (clears) current.filter { it.source == "ai" || it.id.startsWith("ai-") } else emptyList()
    val added = actions.filterIsInstance<com.golddesk.mobile.engine.EdgeAiEngine.ChartAction.DrawHLine>()
        .filter { it.price.isFinite() && it.price > 0.0 }
        .map { act ->
            Drawing(
                id = "ai-${act.id.removePrefix("ai-")}-${java.util.UUID.randomUUID()}",
                symbol = symbol,
                kind = DrawKind.HLine,
                points = listOf(Pt(nowMs / 1000L, act.price)),
                color = 0xFF000000L or (act.colorHex.trim().removePrefix("#").toLongOrNull(16) ?: 0xD9A441L),
                width = if (act.dashed) 2f else 2.5f,
                text = act.label,
                source = "ai",
                keepPrivate = true,
            )
        }
    return AiLinePlan(removed, added)
}

/** Fast 100% on-device local AI bottom sheet launched in place over the Chart or any screen — with press-and-talk voice. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ChartLocalAiSheet(
    symbol: String,
    timeframe: String,
    bars: List<com.golddesk.mobile.engine.EdgeAiEngine.BarInput>,
    digits: Int,
    equity: Double?,
    freeMargin: Double?,
    /** How long ago the last price came, as the chart's own badge counts it. Null when only the candles are known. */
    priceAgeMs: () -> Long? = { null },
    /** The account, for questions about the person's own trades and limits. Null when none is open. */
    account: () -> com.golddesk.mobile.data.CoreState? = { null },
    /** Where price is likely to end up, from the account's own broker. Null without one. */
    ranges: suspend () -> com.golddesk.mobile.data.PriceRanges? = { null },
    initialPrompt: String? = null,
    spokenStart: Boolean = false,
    onChartActions: ((List<com.golddesk.mobile.engine.EdgeAiEngine.ChartAction>) -> Unit)? = null,
    /** The card that works out a size from the account's figures. Null where there is no market for it. */
    sizeCard: (@Composable () -> Unit)? = null,
    onOpenFullDesk: (() -> Unit)? = null,
    onDismiss: () -> Unit,
) {
    val ctx = androidx.compose.ui.platform.LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    var prompt by remember { mutableStateOf("") }
    var lastQuestion by remember(initialPrompt) { mutableStateOf(initialPrompt?.trim().orEmpty()) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var verdict by remember { mutableStateOf<com.golddesk.mobile.engine.EdgeAiEngine.LocalRoutedVerdict?>(null) }
    var speakReplies by remember { mutableStateOf(true) }
    var sizing by remember { mutableStateOf(false) }
    val speaker = remember { AssistantSpeaker(ctx) }
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { speaker.shutdown() } }

    fun runLocal(q: String, speakOut: Boolean) {
        // Nothing asked, nothing answered.
        if (q.isBlank()) return
        scope.launch {
            busy = true
            error = null
            lastQuestion = q
            verdict = null
            runCatching {
                com.golddesk.mobile.engine.EdgeAiEngine.routeOnDevice(
                    context = ctx,
                    symbol = symbol,
                    timeframe = timeframe,
                    bars = bars,
                    prompt = q,
                    equity = equity,
                    freeMargin = freeMargin,
                    priceAgeSec = priceAgeMs()?.div(1_000L),
                    account = account(),
                    ranges = ranges(),
                )
            }.onSuccess { v ->
                verdict = v
                if (v.chartActions.isNotEmpty()) {
                    onChartActions?.invoke(v.chartActions)
                }
                if (speakOut && speakReplies && speaker.ready && v.intent != "unclear") {
                    val spokenText = com.golddesk.mobile.voice.SpeechText.speakable(
                        if (v.action == "WAIT" || !com.golddesk.mobile.engine.EdgeAiEngine.isTradeCall(v.intent)) v.answer else "${v.action} on ${v.symbol} at ${(v.confidence * 100).toInt()} percent. ${v.answer}"
                    )
                    speaker.speak(spokenText)
                }
            }.onFailure { error = it.message ?: "Local AI could not run on this device." }
            busy = false
        }
    }

    val sheetMic = rememberOnDeviceMic(
        onPartial = { prompt = it.take(300) },
        onFinal = { said ->
            prompt = ""
            runLocal(said.take(300), speakOut = true)
        },
        onProblem = { error = it },
    )

    // Once per question. It used to run again on every new candle and put this answer back over a later one.
    LaunchedEffect(symbol, timeframe, initialPrompt) {
        verdict = null
        runLocal(initialPrompt?.trim().orEmpty(), speakOut = spokenStart)
    }

    // Open in full: half open, its last lines were under the phone's own buttons.
    ModalBottomSheet(onDismissRequest = { speaker.stop(); onDismiss() }, sheetState = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("On-Device AI · $symbol $timeframe", style = MaterialTheme.typography.titleMedium)
                    Text(
                        if (bars.size >= 60) "From this chart's ${bars.size} candles. Nothing is sent." else "100% on-device local models",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (speaker.ready) {
                    IconButton(onClick = {
                        speakReplies = !speakReplies
                        if (!speakReplies) speaker.stop()
                    }) {
                        Icon(
                            if (speakReplies) Icons.Filled.VolumeUp else Icons.Filled.VolumeOff,
                            contentDescription = if (speakReplies) "Voice replies on" else "Voice replies muted",
                            tint = if (speakReplies) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                onOpenFullDesk?.let { openDesk ->
                    TextButton(onClick = openDesk) { Text("Full Desk") }
                }
            }
            if (lastQuestion.isNotBlank()) {
                Text("“$lastQuestion”", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
            }
            if (onChartActions != null) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    FilterChip(
                        selected = false,
                        enabled = !busy,
                        onClick = { runLocal("Give me a buy and sell estimate using multiple timeframes on $symbol $timeframe", speakOut = false) },
                        label = { Text("Buy / Sell est") },
                    )
                    FilterChip(
                        selected = false,
                        enabled = !busy,
                        onClick = { runLocal("Draw entry, stop loss, and target lines on $symbol $timeframe", speakOut = false) },
                        label = { Text("Draw levels") },
                    )
                    FilterChip(
                        selected = false,
                        enabled = !busy,
                        onClick = { runLocal("Mark support and resistance zones on $symbol $timeframe", speakOut = false) },
                        label = { Text("Support & Res") },
                    )
                    FilterChip(
                        selected = false,
                        enabled = !busy,
                        onClick = { if (sizeCard != null) sizing = !sizing else runLocal("What lot size fits my margin?", speakOut = false) },
                        label = { Text("Sizing") },
                    )
                    FilterChip(
                        selected = false,
                        enabled = !busy,
                        onClick = { runLocal("Clear AI lines", speakOut = false) },
                        label = { Text("Clear AI lines") },
                    )
                }
            }
            // The chart's own row has a Sizing chip for this.
            if (onChartActions == null && sizeCard != null) TextButton(onClick = { sizing = !sizing }) { Text(if (sizing) "Close the size card" else "Work out a size") }
            if (sizing) sizeCard?.invoke()
            if (sheetMic.panel.covers) {
                ListeningPanel(sheetMic, tag = "chart-ai")
            }
            if (!busy && verdict == null && error == null && !sheetMic.panel.covers) {
                Text(
                    "Ask for a multi-timeframe buy/sell estimate, trend, support and resistance, or risk sizing on $symbol.",
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.testTag("chart-ai-empty"),
                )
            }
            if (busy && verdict == null) {
                Text("Working it out…", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            error?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            verdict?.let { v ->
                val glyph = when (v.action.uppercase()) {
                    "BUY" -> "▲ BUY"
                    "SELL" -> "▼ SELL"
                    else -> if ("Buy est" in v.answer || "Buy zone" in v.answer) "MTF Buy & Sell Estimate" else "Chart Analysis"
                }
                val actionColor = when (v.action.uppercase()) {
                    "BUY" -> ProfitGreen
                    "SELL" -> LossRed
                    else -> MaterialTheme.colorScheme.onSurface
                }
                Surface(shape = RoundedCornerShape(12.dp), tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        // A heading of WAIT over a price or a size would read as advice nobody asked for.
                        if (com.golddesk.mobile.engine.EdgeAiEngine.isTradeCall(v.intent)) {
                            Text(if (v.action == "WAIT") glyph else "$glyph · ${(v.confidence * 100).toInt()}%", style = MaterialTheme.typography.titleMedium, color = actionColor)
                            Text("Margin: ${v.marginNote}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        v.newsLabel?.let {
                            Text("NewsPulse v2: $it", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                        }
                        if (com.golddesk.mobile.engine.EdgeAiEngine.isTradeCall(v.intent) && v.entry != null && v.stopLoss != null && v.takeProfit != null) {
                            Text(
                                String.format(Locale.US, "Entry %,.${digits}f · SL %,.${digits}f · TP %,.${digits}f (1.8R)", v.entry, v.stopLoss, v.takeProfit),
                                style = MaterialTheme.typography.labelMedium,
                            )
                        }
                        Text(v.answer, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (sheetMic.available) {
                    Button(
                        onClick = { sheetMic.toggle() },
                        colors = ButtonDefaults.buttonColors(
                            containerColor = if (sheetMic.listening) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                        ),
                    ) {
                        Icon(
                            if (sheetMic.listening) Icons.Filled.Stop else Icons.Filled.Mic,
                            contentDescription = if (sheetMic.listening) "Stop talking" else "Press and talk",
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
                androidx.compose.material3.OutlinedTextField(
                    value = prompt,
                    onValueChange = { prompt = it },
                    placeholder = { Text("Tap mic to talk, or ask about $symbol…") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                Button(
                    onClick = {
                        val q = prompt.trim()
                        prompt = ""
                        runLocal(q, speakOut = false)
                    },
                    enabled = !busy && prompt.isNotBlank(),
                ) { Text("Ask") }
            }
            Text(
                "AI analysis is educational and probabilistic, not financial advice. Always verify stops, sizing, and broker margin before trading.",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** A moved level in words: "Stop", "Target", "Entry". */
private fun roleWord(role: String): String = when (role) {
    "sl" -> "Stop"
    "tp" -> "Target"
    "entry" -> "Entry"
    else -> role.replaceFirstChar { it.uppercase() }
}

/** What the chart says while no account answers: why it is empty, and the way out. */
@Composable
internal fun ChartConnectPrompt(
    onConnect: () -> Unit,
    modifier: Modifier = Modifier,
    title: String = "Connect an MT5 account to see live prices",
    action: String = "Connect an MT5 account",
) {
    Column(modifier.padding(horizontal = 24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        Button(onClick = onConnect, modifier = Modifier.heightIn(min = MinTap)) { Text(action) }
    }
}

/** The Chart tab with no account at all: the empty state, filling the screen. */
@Composable
internal fun ChartNoAccount(
    contentPadding: PaddingValues,
    title: String = "Connect an MT5 account to see live prices",
    action: String = "Connect an MT5 account",
    onConnect: () -> Unit,
) {
    Box(Modifier.fillMaxSize().padding(contentPadding), contentAlignment = Alignment.Center) {
        ChartConnectPrompt(onConnect, title = title, action = action)
    }
}

/** The auto trend line closest (in price at both anchors) to a manual line, if within one ATR. */
private fun closestCandidate(d: Drawing, lines: List<TrendLine>, model: ChartModel): TrendLine? {
    if (d.points.size < 2) return null
    val atr = model.markup?.atr?.takeIf { it > 0 } ?: return null
    val (a, b) = d.points
    return lines.minByOrNull { l -> abs(valueAt(l, a) - a.price) + abs(valueAt(l, b) - b.price) }
        ?.takeIf { l -> abs(valueAt(l, a) - a.price) <= atr && abs(valueAt(l, b) - b.price) <= atr }
}

private fun valueAt(l: TrendLine, p: Pt): Double {
    val dt = (l.t2 - l.t1).toDouble().takeIf { it != 0.0 } ?: return l.p1
    return l.p1 + (l.p2 - l.p1) * (p.time - l.t1) / dt
}

@Composable
private fun PositionsSheet(model: ChartModel, session: CoreSession, groupActions: GroupActions, onError: (Throwable) -> Unit, onInfo: (String) -> Unit, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    val d = model.spec.digits
    val markets = rememberMarkets(session)
    fun send(label: String, cmd: kotlinx.serialization.json.JsonObject) {
        scope.launch {
            runCatching { session.client.mutate(cmd) }
                .onSuccess { r -> if (r.ok) onInfo("$label done") else onError(IllegalStateException("$label: ${r.error}")); session.refresh() }
                .onFailure(onError)
        }
    }
    var partial by remember { mutableStateOf<CorePosition?>(null) }
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp)) {
        Text("Open trades", style = MaterialTheme.typography.titleLarge)
        if (model.positions.isEmpty()) { Gap(8); Hint("Nothing open. Use Buy / Sell, or hold the chart and choose Order here.") }
        val state = session.state
        val armed = session.connected && state?.engine?.armed == true && !groupActions.busy
        val everything = state?.let { s -> s.positions.map { ManagedTrade.from(it) } + s.orders.map { ManagedTrade.from(it) } }.orEmpty()
        val grouped = tradeGroups(everything, emptyList(), state?.tradeGroups.orEmpty()).filter { it.id.startsWith("merged:") }
        for (g in grouped) {
            val first = g.trades.first()
            val filled = g.trades.filter { !it.pending }
            val net = filled.sumOf { it.net }
            HorizontalDivider(Modifier.padding(vertical = 10.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f))
            Row(Modifier.testTag("chart-group-${g.id}"), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("${markets.label(first.symbol)}  ${if (first.buy) "buy" else "sell"}, ${g.trades.size} trades as one", style = MaterialTheme.typography.titleMedium, color = if (first.buy) ProfitGreen else LossRed)
                    Text(g.trades.joinToString { "#${it.ticket}" }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Text(String.format(Locale.UK, "%+.2f", net), style = MaterialTheme.typography.titleLarge, color = if (net >= 0) ProfitGreen else LossRed)
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                TextButton(enabled = armed && filled.isNotEmpty(), onClick = { groupActions.run(g.trades, "breakeven") }) { Text("Breakeven") }
                TextButton(enabled = armed, onClick = { groupActions.run(g.trades, "levels") }) { Text("Stop and target") }
                TextButton(enabled = armed && filled.isNotEmpty(), onClick = { groupActions.run(g.trades, "half") }) { Text("Close half") }
                TextButton(enabled = !groupActions.busy, onClick = { scope.launch { groupActions.setMerged(g.trades.map { it.ticket }, false) } }) { Text("Split") }
                TextButton(enabled = armed, onClick = { groupActions.run(g.trades, "close") }) { Text("Close all ${g.trades.size}", color = LossRed) }
            }
        }
        if (canMerge(everything)) TextButton(enabled = session.connected && !groupActions.busy, onClick = { groupActions.picking = everything }) { Text("Merge trades") }
        for (p in model.positions) {
            // Each trade is priced by its own instrument, not the chart's: the
            // open position may be BTCUSD while the chart shows gold, and the
            // broker's minimum lot and stop distance differ between them.
            val pSpec = session.state?.specs?.get(p.symbol) ?: model.spec
            val cur = session.quotes[p.symbol]?.let { if (p.isBuy) it.bid else it.ask }
            HorizontalDivider(Modifier.padding(vertical = 10.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("${markets.label(p.symbol)}  ${if (p.isBuy) "buy" else "sell"} ${String.format(Locale.UK, "%.2f", p.volume)}", style = MaterialTheme.typography.titleMedium, color = if (p.isBuy) ProfitGreen else LossRed)
                    Text("from ${String.format(Locale.UK, "%.${pSpec.digits}f", p.priceOpen)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Text(String.format(Locale.UK, "%+.2f", p.net), style = MaterialTheme.typography.titleLarge, color = if (p.net >= 0) ProfitGreen else LossRed)
            }
            // An action that cannot succeed is not offered: 0.01 lots cannot be
            // split, and a stop the broker would refuse is not a breakeven.
            val canSplit = Sizing.canSplit(pSpec, p.volume)
            val canBe = Sizing.breakevenAvailable(pSpec, p.isBuy, p.priceOpen, cur ?: 0.0, p.sl)
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                if (canBe) TextButton(onClick = { send("Breakeven", CoreCommands.modifyPosition(p.ticket, Sizing.roundPrice(pSpec, p.priceOpen), p.tp)) }) { Text("Breakeven now") }
                if (canSplit) TextButton(onClick = { partial = p }) { Text("Close part") }
                TextButton(onClick = { send("Close", CoreCommands.close(p.ticket)); onDone() }) { Text("Close", color = LossRed) }
            }
        }
    }
    partial?.let { pp ->
        val pSpec = session.state?.specs?.get(pp.symbol) ?: model.spec
        PartialCloseDialog(
            position = pp,
            spec = pSpec,
            currency = session.state?.currency.orEmpty(),
            onDismiss = { partial = null },
            onClose = { vol -> partial = null; send("Partial close", CoreCommands.close(pp.ticket, vol)) },
        )
    }
}

@Composable
private fun OrderBar(
    /** Buy or Sell pulled onto the chart: [onDrop] gets the price it was let go at. */
    drag: OrderDrag,
    onDrop: (Boolean, Double) -> Unit,
    model: ChartModel,
    session: CoreSession,
    defaults: QuickTradeDefaults,
    oneClick: Boolean,
    /** Asks about one-click first when it has never been answered; true when it asked, and then nothing is sent. */
    asksOneClick: () -> Boolean,
    attachProtection: Boolean,
    /** The trader's rule that asks for a stop here. With none set up, Buy and Sell open the ticket to ask for it. */
    stopRule: String?,
    /** Quick trades stopped carrying a stop and target by themselves, and this trader has not read that yet. */
    changed: Boolean,
    onSettings: () -> Unit,
    expanded: Boolean,
    /** Under the toolbar (its divider below) rather than above the tabs (its divider above). */
    top: Boolean = false,
    /** Sideways: one tight row, and the note only while a trade is on its way. */
    compact: Boolean = false,
    /** Over the chart: two price pills and the size between them, no bar, no steppers. */
    floating: Boolean = false,
    onTicket: (Boolean, String?) -> Unit,
    onStep: ((QuickTradeDefaults) -> Unit)? = null,
    /** Whether the trader has already said that one tap may send this market's largest size. */
    mostOk: (Double) -> Boolean = { false },
    onMostOk: (Double) -> Unit = {},
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val armed = session.state?.engine?.armed == true
    var sending by remember(session) { mutableStateOf(false) }
    val quote = session.quotes[model.symbol]
    val spec = session.state?.specs?.get(model.symbol)
    val d = spec?.digits ?: model.spec.digits
    val freshQuote = quote != null && quote.bid.isFinite() && quote.ask.isFinite() &&
        quote.bid > 0 && quote.ask >= quote.bid && quote.timeMs > 0 &&
        model.nowMs - quote.timeMs in -5_000L..30_000L
    val canSend = armed && session.connected && freshQuote && spec != null && !sending
    val equity = session.state?.equity ?: 0.0
    val buyPlan = quickTradePlan(defaults, spec, equity, quote?.ask ?: 0.0, true, attachProtection, session.state?.currency.orEmpty())
    val sellPlan = quickTradePlan(defaults, spec, equity, quote?.bid ?: 0.0, false, attachProtection, session.state?.currency.orEmpty())

    // Sends on the tap. Otherwise the tap opens the ticket, which asks for a stop when a rule or sizing by risk needs one.
    val direct = oneClick && !changed && (attachProtection || stopRule == null && defaults.mode == "lots")

    if (direct) for (lots in setOf(buyPlan.volume, sellPlan.volume)) androidx.compose.runtime.key(lots) {
        LaunchedEffect(session, model.symbol, session.connected) {
            // A size being stepped is looked up once it stands.
            delay(300)
            while (session.connected) { SizeAsk.prepare(session, model.symbol, lots); delay(SizeAsk.AGAIN_MS) }
        }
    }

    var askMost by remember(session, model.symbol) { mutableStateOf<Boolean?>(null) }
    fun send(buy: Boolean) {
        if (asksOneClick()) return
        if (!direct) { onTicket(buy, null); return }
        if (!canSend || sending) return
        val symbol = model.symbol
        val plan = if (buy) buyPlan else sellPlan
        if (plan.error != null) { onError(IllegalStateException(plan.error)); return }
        val volume = plan.volume
        if (com.golddesk.mobile.data.OrderSize.isMost(volume, spec!!) && !mostOk(volume)) { askMost = buy; return }
        sending = true
        scope.launch {
            try {
                if (!SizeAsk.ok(session, symbol, volume, oneTap = true)) return@launch
                val what = "${if (buy) "Buy" else "Sell"} $symbol ${com.golddesk.mobile.trading.TradeMath.format(volume)} lots"
                val state = runCatching { session.client.oneClick(CoreCommands.market(symbol, buy, volume, plan.stop, plan.target, "oneclick")) }
                    .fold({ com.golddesk.mobile.data.SendState.of(it) }, { com.golddesk.mobile.data.SendState.of(it) })
                if (state is com.golddesk.mobile.data.SendState.Refused) onError(IllegalStateException("$what: ${state.words(session.paper != null)}"))
                else onInfo("$what: ${state.words(session.paper != null)}")
                session.refresh()
            } finally { sending = false }
        }
    }

    askMost?.let { buy ->
        val lots = (if (buy) buyPlan else sellPlan).volume
        AlertDialog(
            onDismissRequest = { askMost = null },
            title = { Text("${if (buy) "Buy" else "Sell"} ${com.golddesk.mobile.data.OrderSize.words(lots)}?") },
            text = { Text("That is the most this market allows. If you say yes, 1-click sends this size at once from now on.") },
            confirmButton = { Button(onClick = { askMost = null; if (lots > 0) { onMostOk(lots); send(buy) } }) { Text("Yes, send it") } },
            dismissButton = { TextButton(onClick = { askMost = null }) { Text("Not now") } },
        )
    }

    if (!expanded) return

    if (!top && !floating) HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
    // MT5's shape: Sell price | size stepper | Buy price, one compact row under
    // the toolbar or in the thumb zone. Hold either price for the full ticket (New trade).
    val priceWidth = if (floating) Modifier.widthIn(min = 100.dp).heightIn(min = MinTap) else null
    Row((if (floating) Modifier else Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp)), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        PriceButton(
            label = Glyph.DOWN + " Sell", price = quote?.bid ?: 0.0, live = freshQuote, digits = d, color = LossRed,
            enabled = if (direct) canSend && sellPlan.error == null else !sending,
            onClick = { send(false) }, onLongClick = { onTicket(false, null) }, modifier = (priceWidth ?: Modifier.weight(1f)).dragsOrder(drag, model, false, onDrop),
        )

        // Size, with MT5's minus / plus either side of it. Stepping by the
        // broker's own volume step means every value offered is one the broker
        // will accept. Tap the number for presets or to type one.
        val step = spec?.volumeStep ?: 0.01
        val floor = spec?.volumeMin ?: 0.01
        val ceiling = spec?.volumeMax ?: Double.MAX_VALUE
        val steppable = onStep != null
        // Over the chart the size is one chip (tap it for presets or to type); the steppers stay on the bar.
        val stepButtons = steppable && !floating
        if (stepButtons) {
            LotStep("−", enabled = !sending && canStep(defaults, -1, step, floor, ceiling)) {
                onStep!!(stepped(defaults, -1, step, floor, ceiling))
            }
        }
        var sizeMenu by remember { mutableStateOf(false) }
        var typing by remember { mutableStateOf(false) }
        Box {
            TextButton(onClick = { if (steppable) sizeMenu = true else onSettings() }, enabled = !sending, contentPadding = PaddingValues(horizontal = 4.dp),
                modifier = Modifier.heightIn(min = MinTap).then(if (floating) Modifier.background(MaterialTheme.colorScheme.background.copy(alpha = 0.8f), RoundedCornerShape(Radius.control)) else Modifier)) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(sizeText(defaults), style = MaterialTheme.typography.titleMedium, maxLines = 1, softWrap = false)
                    Text(barCaption(defaults, oneClick, attachProtection), maxLines = 1, softWrap = false, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            DropdownMenu(expanded = sizeMenu, onDismissRequest = { sizeMenu = false }) {
                for (preset in sizePresets(defaults.mode, floor, ceiling)) {
                    val next = withSize(defaults, preset)
                    DropdownMenuItem(
                        text = { Text((if (sizeText(next) == sizeText(defaults)) "✓ " else "") + sizeText(next) + " " + (if (defaults.mode == "lots" && next.lots == 1.0) "lot" else sizeUnit(defaults.mode))) },
                        onClick = { sizeMenu = false; onStep?.invoke(next) },
                    )
                }
                HorizontalDivider()
                DropdownMenuItem(text = { Text("Type a size…") }, onClick = { sizeMenu = false; typing = true })
                DropdownMenuItem(text = { Text("Size, stop and target…") }, onClick = { sizeMenu = false; onSettings() })
            }
        }
        if (typing) TypeSizeDialog(defaults, spec, onDismiss = { typing = false }) { value ->
            typing = false
            onStep?.invoke(withSize(defaults, value))
        }
        if (stepButtons) {
            LotStep("+", enabled = !sending && canStep(defaults, 1, step, floor, ceiling)) {
                onStep!!(stepped(defaults, 1, step, floor, ceiling))
            }
        }

        PriceButton(
            label = Glyph.UP + " Buy", price = quote?.ask ?: 0.0, live = freshQuote, digits = d, color = ProfitGreen,
            enabled = if (direct) canSend && buyPlan.error == null else !sending,
            onClick = { send(true) }, onLongClick = { onTicket(true, null) }, modifier = (priceWidth ?: Modifier.weight(1f)).dragsOrder(drag, model, true, onDrop),
        )
    }
    // One line, only when it has something to say: why the prices cannot be
    // tapped, or that a trade is on its way. "No live price" is the boxes' own
    // disabled state, so it is not repeated here.
    // High-impact news close by: said on the bar before the tap, not after the spike.
    val newsSoon = model.news.filter { !it.released }.map { it to (it.timestamp * 1000 - model.nowMs) / 60_000.0 }
        .filter { (_, mins) -> mins > -5 && mins <= 30 }.minByOrNull { kotlin.math.abs(it.second) }
    // Over the chart a note needs its own ground to be read against the candles.
    val noteBack = if (floating) Modifier.padding(top = 4.dp).background(MaterialTheme.colorScheme.background.copy(alpha = 0.85f), RoundedCornerShape(6.dp)) else Modifier
    val note = when {
        sending -> "Placing trade…"
        !session.connected -> "Account offline"
        defaults.clearedWords(spec) != null -> defaults.clearedWords(spec) + "."
        // Disarmed state is already shown cleanly in the top DeskStatusStrip — no duplicate line needed.
        armed && freshQuote && direct -> sellPlan.error ?: buyPlan.error
        else -> null
    }
    newsSoon?.takeIf { !compact }?.let { (ev, mins) ->
        Text(Glyph.UP + " " + (if (mins >= 1) "${ev.name} in ${mins.toInt()} min" else "${ev.name} is out now") + ": spreads widen and stops can slip.",
            style = MaterialTheme.typography.bodySmall, color = WarnAmber, maxLines = 2, modifier = noteBack.padding(start = if (floating) 6.dp else 12.dp, end = 12.dp, bottom = 2.dp))
    }
    note?.takeIf { !compact || sending }?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = if (compact) 1 else 2, overflow = TextOverflow.Ellipsis, modifier = noteBack.padding(start = if (floating) 6.dp else 12.dp, end = 12.dp, bottom = 4.dp)) }
    if (top && !floating && !compact) HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
}

/** Under the size: what the number is, and what a tap will do that cannot be seen from the prices. */
private class MoneyAsk(val title: String, val text: String, val action: String, val go: () -> Unit)

internal fun barCaption(d: QuickTradeDefaults, oneClick: Boolean, protection: Boolean): String = listOfNotNull(
    if (oneClick) "1-click" else when (d.mode) { "lots" -> "lots"; "percent" -> "risk"; else -> "cash" },
    if (protection) (if (d.targetDistance > 0) "SL+TP" else "SL") else null,
).joinToString(" ") + " ⌄"

/** The bar's size as a number: lots, percent of equity or cash at risk. */
private fun sizeText(d: QuickTradeDefaults): String = when (d.mode) {
    "percent" -> "${d.riskPct}%"
    "cash" -> String.format(Locale.UK, "%.2f", d.riskCash)
    else -> if (d.lots > 0) String.format(Locale.UK, "%.4f", d.lots).trimEnd('0').trimEnd('.') else "Set size"
}

private fun sizeUnit(mode: String): String = when (mode) { "lots" -> "lots"; "percent" -> "risk"; else -> "at risk" }

/** The sizes offered in the size menu, for whatever the bar sizes by. */
internal fun sizePresets(mode: String, floor: Double, ceiling: Double): List<Double> = when (mode) {
    "percent" -> listOf(0.25, 0.5, 1.0, 2.0)
    "cash" -> listOf(5.0, 10.0, 25.0, 50.0, 100.0)
    else -> listOf(0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0).filter { it in floor..ceiling }.ifEmpty { listOf(floor) }
}

/** [d] with its size set to [value], exactly. [typedSizeProblem] says first whether that can be sent. */
internal fun withSize(d: QuickTradeDefaults, value: Double): QuickTradeDefaults = when (d.mode) {
    "percent" -> d.copy(riskPct = value)
    "cash" -> d.copy(riskCash = value)
    else -> d.withLots(value)
}

/** Why what was typed for the bar's size cannot be kept, or null. With 1-click on, nothing asks again before the order. */
internal fun typedSizeProblem(mode: String, text: String, spec: com.golddesk.mobile.data.CoreSpec?): String? {
    val value = com.golddesk.mobile.data.OrderSize.typed(text)
    return when {
        mode == "lots" -> com.golddesk.mobile.data.OrderSize.problem(value, spec ?: com.golddesk.mobile.data.OrderSize.undescribed(""))
        !value.isFinite() -> "The size isn’t a number"
        value <= 0 -> "Enter how much to risk"
        mode == "percent" && value > 100 -> "The most you can risk is 100%"
        else -> null
    }
}

/** Type an exact size; one the market does not take is refused with the reason, never rounded. */
@Composable
private fun TypeSizeDialog(defaults: QuickTradeDefaults, spec: com.golddesk.mobile.data.CoreSpec?, onDismiss: () -> Unit, onSave: (Double) -> Unit) {
    var text by remember { mutableStateOf(if (defaults.mode == "lots" && defaults.lots <= 0) "" else sizeText(defaults).trimEnd('%')) }
    val problem = typedSizeProblem(defaults.mode, text, spec)
    val note = problem?.let { "$it." } ?: if (defaults.mode == "lots" && spec == null) com.golddesk.mobile.data.OrderSize.NOT_KNOWN else null
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Trade size") },
        text = {
            androidx.compose.material3.OutlinedTextField(
                value = text, onValueChange = { text = it }, singleLine = true,
                label = { Text(when (defaults.mode) { "lots" -> "Lots"; "percent" -> "Risk, % of equity"; else -> "Cash at risk" }) },
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.Decimal),
                isError = problem != null, supportingText = note?.let { { Text(it) } },
            )
        },
        confirmButton = { Button(onClick = { onSave(com.golddesk.mobile.data.OrderSize.typed(text)) }, enabled = problem == null) { Text("Save size") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** How long a price has been standing still, in the largest unit that reads. */
internal fun stale(ageMs: Long): String {
    val s = ageMs / 1000
    return when {
        s >= 7200 -> "${s / 3600}h"
        s >= 120 -> "${s / 60}m"
        else -> "${s}s"
    }
}

/**
 * Buy/sell box: what it does and the price it does it at. Tap trades (or opens
 * the ticket when one tap is off); hold for the full ticket. With no live
 * price the box says so instead of a number.
 */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun PriceButton(
    label: String,
    price: Double,
    live: Boolean,
    digits: Int,
    color: androidx.compose.ui.graphics.Color,
    enabled: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val on = enabled && live
    val shape = RoundedCornerShape(Radius.control)
    val bg = when {
        on -> color.copy(alpha = 0.92f)
        live -> color.copy(alpha = 0.10f)
        else -> MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.6f)
    }
    val border = when {
        on -> null
        live -> androidx.compose.foundation.BorderStroke(1.dp, color.copy(alpha = 0.35f))
        else -> androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.25f))
    }
    val fg = when {
        on -> if (Palette.dark) androidx.compose.ui.graphics.Color.Black else androidx.compose.ui.graphics.Color.White
        live -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.85f)
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    val labelFg = when {
        on -> fg.copy(alpha = 0.88f)
        live -> color.copy(alpha = 0.90f)
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    Surface(
        shape = shape,
        color = bg,
        contentColor = fg,
        border = border,
        modifier = modifier.heightIn(min = 42.dp).clip(shape)
            .combinedClickable(enabled = enabled, onClick = onClick, onLongClick = onLongClick, onLongClickLabel = "New trade")
            .semantics { role = androidx.compose.ui.semantics.Role.Button },
    ) {
        Column(Modifier.padding(vertical = 3.dp, horizontal = 6.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
            Text(label, style = MaterialTheme.typography.labelSmall, color = labelFg, maxLines = 1)
            Text(
                if (live && price > 0) String.format(Locale.UK, "%.${digits}f", price) else "No live price",
                style = (if (live && price > 0) MaterialTheme.typography.titleSmall else MaterialTheme.typography.labelMedium).copy(fontFeatureSettings = "tnum"),
                color = fg,
                textAlign = TextAlign.Center, maxLines = 1, softWrap = false,
            )
        }
    }
}

/** (title, what it is in a line, ticket type; null is a trade at the price now). */
private val ORDER_KINDS: List<Triple<String, String, String?>> = listOf(
    Triple("Market", "Fills now, at the price on the screen.", null),
    Triple("Limit", "Waits for a better price than now: buy lower, sell higher.", "limit"),
    Triple("Stop", "Waits for price to break through a level, then fills.", "stop"),
    Triple("Stop-limit", "A limit order that is placed once a level breaks.", "stop_limit"),
)

/** Sell or Buy with its live price, filled in its colour, as TradingView's order panel shows them. */
@Composable
private fun SideButton(buy: Boolean, price: Double, digits: Int, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colour = if (buy) ProfitGreen else LossRed
    val ink = if (Palette.dark) androidx.compose.ui.graphics.Color.Black else androidx.compose.ui.graphics.Color.White
    Surface(
        shape = RoundedCornerShape(Radius.control), color = colour,
        modifier = modifier.heightIn(min = MinTap).clip(RoundedCornerShape(Radius.control)).clickable(onClickLabel = if (buy) "Buy" else "Sell", onClick = onClick),
    ) {
        Column(Modifier.padding(vertical = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(if (buy) Glyph.UP + " Buy" else Glyph.DOWN + " Sell", style = MaterialTheme.typography.labelLarge, color = ink)
            Text(if (price > 0) String.format(Locale.UK, "%.${digits}f", price) else "—", style = MaterialTheme.typography.titleLarge, color = ink, maxLines = 1)
        }
    }
}

internal object DrawWords {
    const val TAPS = "one tap for a level or a note, two for a line or a box, three for a channel."
}

/** A drawing tool as a tile: its shape, drawn, over its name. */
@Composable
private fun DrawTile(kind: DrawKind, chosen: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val ink = if (chosen) scheme.primary else scheme.onSurface
    Surface(
        shape = RoundedCornerShape(Radius.control), color = scheme.surfaceVariant.copy(alpha = if (chosen) 0.9f else 0.5f),
        border = if (chosen) androidx.compose.foundation.BorderStroke(1.dp, scheme.primary) else null,
        modifier = modifier.clip(RoundedCornerShape(Radius.control)).clickable(onClickLabel = "Draw a ${kind.label.lowercase()}", onClick = onClick),
    ) {
        Column(Modifier.padding(vertical = 10.dp, horizontal = 6.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            androidx.compose.foundation.Canvas(Modifier.size(width = 44.dp, height = 28.dp)) {
                val w = size.width; val h = size.height; val t = 2.dp.toPx()
                fun line(x1: Float, y1: Float, x2: Float, y2: Float, dash: Boolean = false) = drawLine(ink, androidx.compose.ui.geometry.Offset(x1 * w, y1 * h), androidx.compose.ui.geometry.Offset(x2 * w, y2 * h), t,
                    pathEffect = if (dash) androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(4f, 4f)) else null)
                fun dot(x: Float, y: Float) = drawCircle(ink, 2.5.dp.toPx(), androidx.compose.ui.geometry.Offset(x * w, y * h))
                when (kind) {
                    DrawKind.TrendLine -> { line(0.1f, 0.85f, 0.9f, 0.15f); dot(0.1f, 0.85f); dot(0.9f, 0.15f) }
                    DrawKind.Ray -> { line(0.1f, 0.8f, 1f, 0.2f); dot(0.1f, 0.8f) }
                    DrawKind.HLine -> line(0f, 0.5f, 1f, 0.5f)
                    DrawKind.HRay -> { line(0.3f, 0.5f, 1f, 0.5f); dot(0.3f, 0.5f) }
                    DrawKind.VLine -> line(0.5f, 0f, 0.5f, 1f)
                    DrawKind.Rect -> drawRect(ink, androidx.compose.ui.geometry.Offset(0.15f * w, 0.2f * h), androidx.compose.ui.geometry.Size(0.7f * w, 0.6f * h), style = androidx.compose.ui.graphics.drawscope.Stroke(t))
                    DrawKind.Fib -> for (y in listOf(0.1f, 0.4f, 0.6f, 0.9f)) line(0.1f, y, 0.9f, y, dash = y == 0.4f || y == 0.6f)
                    DrawKind.FibExt -> { line(0.1f, 0.9f, 0.45f, 0.3f); line(0.45f, 0.3f, 0.6f, 0.6f); line(0.6f, 0.1f, 1f, 0.1f, dash = true) }
                    DrawKind.Channel -> { line(0.05f, 0.75f, 0.95f, 0.35f); line(0.05f, 0.45f, 0.95f, 0.05f) }
                    DrawKind.Arrow -> { line(0.1f, 0.8f, 0.9f, 0.2f); line(0.9f, 0.2f, 0.68f, 0.24f); line(0.9f, 0.2f, 0.82f, 0.48f) }
                    DrawKind.Ellipse -> drawOval(ink, androidx.compose.ui.geometry.Offset(0.1f * w, 0.15f * h), androidx.compose.ui.geometry.Size(0.8f * w, 0.7f * h), style = androidx.compose.ui.graphics.drawscope.Stroke(t))
                    DrawKind.Text -> { line(0.3f, 0.2f, 0.7f, 0.2f); line(0.5f, 0.2f, 0.5f, 0.85f) }
                    DrawKind.LongPosition -> {
                        drawRect(ProfitGreen.copy(alpha = 0.35f), androidx.compose.ui.geometry.Offset(0.12f * w, 0.12f * h), androidx.compose.ui.geometry.Size(0.76f * w, 0.42f * h))
                        drawRect(LossRed.copy(alpha = 0.35f), androidx.compose.ui.geometry.Offset(0.12f * w, 0.54f * h), androidx.compose.ui.geometry.Size(0.76f * w, 0.34f * h))
                        line(0.12f, 0.54f, 0.88f, 0.54f)
                    }
                    DrawKind.ShortPosition -> {
                        drawRect(LossRed.copy(alpha = 0.35f), androidx.compose.ui.geometry.Offset(0.12f * w, 0.12f * h), androidx.compose.ui.geometry.Size(0.76f * w, 0.34f * h))
                        drawRect(ProfitGreen.copy(alpha = 0.35f), androidx.compose.ui.geometry.Offset(0.12f * w, 0.46f * h), androidx.compose.ui.geometry.Size(0.76f * w, 0.42f * h))
                        line(0.12f, 0.46f, 0.88f, 0.46f)
                    }
                    DrawKind.Measure -> {
                        drawRect(ink.copy(alpha = 0.22f), androidx.compose.ui.geometry.Offset(0.15f * w, 0.2f * h), androidx.compose.ui.geometry.Size(0.7f * w, 0.6f * h))
                        line(0.15f, 0.5f, 0.85f, 0.5f, dash = true)
                        line(0.5f, 0.2f, 0.5f, 0.8f, dash = true)
                    }
                    DrawKind.AnchoredVwap -> {
                        dot(0.14f, 0.78f)
                        line(0.14f, 0.78f, 0.52f, 0.48f)
                        line(0.52f, 0.48f, 0.92f, 0.26f)
                    }
                    DrawKind.FixedRangeProfile -> {
                        for ((idx, frac) in listOf(0.35f, 0.72f, 0.55f, 0.28f).withIndex()) {
                            drawRect(ink.copy(alpha = if (idx == 1) 0.85f else 0.45f), androidx.compose.ui.geometry.Offset(0.14f * w, (0.16f + idx * 0.18f) * h), androidx.compose.ui.geometry.Size(frac * 0.72f * w, 0.13f * h))
                        }
                    }
                    DrawKind.PriceRange -> {
                        drawRect(ink.copy(alpha = 0.22f), androidx.compose.ui.geometry.Offset(0.15f * w, 0.2f * h), androidx.compose.ui.geometry.Size(0.7f * w, 0.6f * h))
                        line(0.5f, 0.2f, 0.5f, 0.8f)
                    }
                    DrawKind.PathLine -> {
                        line(0.1f, 0.8f, 0.48f, 0.25f)
                        line(0.48f, 0.25f, 0.9f, 0.65f)
                        dot(0.48f, 0.25f)
                    }
                }
            }
            Text(kind.label, style = MaterialTheme.typography.labelMedium, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Controls for the position or order whose line you tapped. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TradeLineSheet(
    line: TradeLine,
    model: ChartModel,
    session: CoreSession,
    onDismiss: () -> Unit,
    onModify: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val spec = model.spec
    val d = spec.digits
    val position: CorePosition? = if (line.isOrder) null else model.positions.firstOrNull { it.ticket == line.ticket }
    val order: CoreOrder? = if (line.isOrder) model.orders.firstOrNull { it.ticket == line.ticket } else null
    var editing by remember { mutableStateOf(false) }
    var partial by remember { mutableStateOf(false) }
    var partialsSheet by remember { mutableStateOf(false) }

    fun send(label: String, cmd: kotlinx.serialization.json.JsonObject) {
        scope.launch {
            runCatching { session.client.mutate(cmd) }
                .onSuccess { r -> if (r.ok) onInfo("$label done") else onError(IllegalStateException("$label: ${r.error}")); session.refresh() }
                .onFailure(onError)
            onDismiss()
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp)) {
            if (position != null) {
                Text("${position.symbol}  ${if (position.isBuy) "buy" else "sell"} ${String.format(Locale.UK, "%.2f", position.volume)}", style = MaterialTheme.typography.titleLarge, color = if (position.isBuy) ProfitGreen else LossRed)
                Text(com.golddesk.mobile.data.Money.format(position.net, session.state?.currency.orEmpty(), signed = true), style = MaterialTheme.typography.headlineSmall, color = if (position.net >= 0) ProfitGreen else LossRed)
                Gap(6)
                KeyValue("Opened at", String.format(Locale.UK, "%.${d}f", position.priceOpen))
                KeyValue("Stop", if (position.sl > 0) String.format(Locale.UK, "%.${d}f", position.sl) else "none")
                KeyValue("Target", if (position.tp > 0) String.format(Locale.UK, "%.${d}f", position.tp) else "none")
                KeyValue("Ticket", "#${position.ticket}")
                Gap(10)
                Button(onClick = { send("Close", CoreCommands.close(position.ticket)) }, modifier = Modifier.fillMaxWidth(), colors = ButtonDefaults.buttonColors(containerColor = LossRed)) { Text("Close position") }
                // Offer only the actions the broker would accept on this trade.
                val cur = session.quotes[position.symbol]?.let { if (position.isBuy) it.bid else it.ask }
                val canSplit = Sizing.canSplit(spec, position.volume)
                val canBe = Sizing.breakevenAvailable(spec, position.isBuy, position.priceOpen, cur ?: 0.0, position.sl)
                if (canSplit || canBe) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (canSplit) OutlinedButton(onClick = { partial = true }, modifier = Modifier.weight(1f)) { Text("Close part") }
                        if (canBe) OutlinedButton(onClick = { send("Breakeven", CoreCommands.modifyPosition(position.ticket, Sizing.roundPrice(spec, position.priceOpen), position.tp)) }, modifier = Modifier.weight(1f)) { Text("Breakeven now") }
                    }
                }
                TextButton(onClick = { editing = true }, modifier = Modifier.fillMaxWidth()) { Text("Change stop / target…") }
                TextButton(onClick = { partialsSheet = true }, modifier = Modifier.fillMaxWidth()) { Text("Take partials by itself…") }
            } else if (order != null) {
                Text("${order.symbol}  ${order.kind.replace('_', ' ')} ${String.format(Locale.UK, "%.2f", order.volume)}", style = MaterialTheme.typography.titleLarge)
                Gap(6)
                KeyValue("Entry", String.format(Locale.UK, "%.${d}f", order.price))
                KeyValue("Stop", if (order.sl > 0) String.format(Locale.UK, "%.${d}f", order.sl) else "none")
                KeyValue("Target", if (order.tp > 0) String.format(Locale.UK, "%.${d}f", order.tp) else "none")
                KeyValue("Ticket", "#${order.ticket}")
                Gap(10)
                Button(onClick = { send("Cancel", CoreCommands.cancel(order.ticket)) }, modifier = Modifier.fillMaxWidth(), colors = ButtonDefaults.buttonColors(containerColor = LossRed)) { Text("Cancel order") }
                TextButton(onClick = { editing = true }, modifier = Modifier.fillMaxWidth()) { Text("Change price, stop or target…") }
                TextButton(onClick = { partialsSheet = true }, modifier = Modifier.fillMaxWidth()) { Text("Take partials by itself…") }
            } else {
                Hint("This trade is no longer open.")
            }
            Hint("Tip: drag the stop or target line on the chart to move it.")
        }
    }

    if (editing) {
        if (position != null) {
            EditStopsDialog(title = "Position #${position.ticket}", spec = spec, price = null, sl = position.sl, tp = position.tp, onDismiss = { editing = false }) { _, sl, tp ->
                editing = false; onModify(); send("Modify", CoreCommands.modifyPosition(position.ticket, sl, tp))
            }
        } else if (order != null) {
            EditStopsDialog(title = "Order #${order.ticket}", spec = spec, price = order.price, sl = order.sl, tp = order.tp, onDismiss = { editing = false }) { price, sl, tp ->
                editing = false; onModify(); send("Modify order", CoreCommands.modifyOrder(order.ticket, price ?: order.price, sl, tp))
            }
        }
    }
    if (partial && position != null) {
        PartialCloseDialog(
            position = position,
            spec = spec,
            currency = session.state?.currency.orEmpty(),
            onDismiss = { partial = false },
            onClose = { vol -> partial = false; send("Partial close", CoreCommands.close(position.ticket, vol)) },
        )
    }
    if (partialsSheet) {
        val managed = position?.let { com.golddesk.mobile.data.ManagedTrade.from(it) }
            ?: order?.let { com.golddesk.mobile.data.ManagedTrade.from(it) }
        if (managed != null) {
            PartialsSheet(
                session = session,
                trade = managed,
                spec = spec,
                onDismiss = { partialsSheet = false; onDismiss() },
                onInfo = onInfo,
                onError = onError,
            )
        }
    }
}

/**
 * Round a stepped lot size onto the broker's grid and into its limits.
 *
 * Stepping repeatedly accumulates binary error -- 0.01 added eight times is not
 * 0.08 -- and a volume off the grid is rejected at the broker, so every step
 * snaps back to a whole number of steps.
 */
/**
 * One press of minus or plus, on whichever number the bar is currently sizing
 * by. Lots move by the broker's volume step; risk moves by a step you would
 * actually choose, not by a volume step, which would mean nothing.
 */
internal fun stepped(d: QuickTradeDefaults, direction: Int, step: Double, floor: Double, ceiling: Double): QuickTradeDefaults = when (d.mode) {
    // A press that would leave the range changes nothing: it never lands on the nearest end of it.
    "percent" -> (Math.round((d.riskPct + direction * 0.05) * 100.0) / 100.0).let { if (it in 0.05..100.0) d.copy(riskPct = it) else d }
    "cash" -> (Math.round((d.riskCash + direction * 1.0) * 100.0) / 100.0).let { if (it >= 1.0) d.copy(riskCash = it) else d }
    else -> snapLots(d.lots + direction * step, step, -Double.MAX_VALUE, Double.MAX_VALUE).let { if (it in floor - 1e-9..ceiling + 1e-9) d.withLots(it) else d }
}

/** Whether that press would actually change anything. */
internal fun canStep(d: QuickTradeDefaults, direction: Int, step: Double, floor: Double, ceiling: Double): Boolean =
    stepped(d, direction, step, floor, ceiling) != d

internal fun snapLots(value: Double, step: Double, floor: Double, ceiling: Double): Double {
    if (step <= 0.0) return value.coerceIn(floor, ceiling)
    val steps = Math.round(value / step).toDouble()
    return (steps * step).coerceIn(floor, ceiling)
}

@Composable
private fun LotStep(label: String, enabled: Boolean, onClick: () -> Unit) {
    TextButton(onClick = onClick, enabled = enabled, contentPadding = PaddingValues(horizontal = 4.dp), modifier = Modifier.sizeIn(minWidth = MinTap, minHeight = MinTap)) {
        Text(label, style = MaterialTheme.typography.titleLarge)
    }
}
