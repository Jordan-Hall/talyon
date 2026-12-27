package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ActivePineChartScript
import com.golddesk.mobile.chart.ChartBox
import com.golddesk.mobile.chart.ChartBoxStore
import com.golddesk.mobile.chart.ChartHidden
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.ChartOrder
import com.golddesk.mobile.chart.ChartShown
import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.OneClickWords
import com.golddesk.mobile.chart.Overlay
import com.golddesk.mobile.chart.PeriodLevels
import com.golddesk.mobile.chart.PineChartBus
import com.golddesk.mobile.chart.SplitLayout
import com.golddesk.mobile.chart.StudyDrawing
import com.golddesk.mobile.chart.StudyKeys
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.chart.VolumePlacement
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.data.SendState
import com.golddesk.mobile.data.quickTradePlan
import kotlinx.coroutines.launch

/** What the chart shows, what it hides and where its Buy and Sell bar is: read from what is saved, and saved again on every change. */
internal class ChartParts(private val model: ChartModel, private val prefs: Prefs, private val onInfo: (String) -> Unit) {
    /** Counted on each change made here, so the chart settings are sent to the other apps. */
    var changes by mutableStateOf(0); private set
    /** "top", "bottom", "chart" or "hidden". */
    var barPlace by mutableStateOf("top"); private set
    var oneClick by mutableStateOf(false)
    var askOneClick by mutableStateOf(false)
    var layoutOpen by mutableStateOf(false)
    var orderKindsOpen by mutableStateOf(false)
    /** The kind picked in the order sheet: "limit" or "stop". The price that is pressed has the last word. */
    var wantedKind by mutableStateOf("limit")
    private var lastVolume = VolumePlacement.BOTTOM

    init { load() }

    fun load() {
        model.hidden = ChartHidden.parse(prefs.chartHidden)
        model.switchedOff = ChartShown.off(prefs.chartShow)
        barPlace = prefs.tradeBarPlace ?: "top"
        oneClick = prefs.oneClick
    }

    fun hide(key: String, hidden: Boolean) {
        if (hidden == model.isHidden(key)) return
        prefs.chartHidden = ChartHidden.edited(prefs.chartHidden, key, hidden)
        model.hidden = ChartHidden.parse(prefs.chartHidden)
        changes++; model.touch()
    }

    fun show(key: String, shown: Boolean) {
        if (shown == model.shows(key)) return
        prefs.chartShow = ChartShown.with(prefs.chartShow, key, shown)
        model.switchedOff = ChartShown.off(prefs.chartShow)
        if (key == ChartShown.CROSSHAIR && !shown) { model.crosshair = null; model.crosshairAnchor = null }
        changes++; model.touch()
    }

    fun flip(key: String) = show(key, !model.shows(key))

    fun putBar(place: String) {
        prefs.tradeBarPlace = place
        barPlace = place
        changes++
    }

    /** Hidden, or back where it last was. */
    fun flipBar() = putBar(if (barPlace == "hidden") prefs.orderBarPosition else "hidden")

    /** Buy or Sell pressed while one-click is only on because an earlier version turned it on: asks, and sends nothing. */
    fun asksOneClick(): Boolean = prefs.oneClickUnanswered.also { if (it) askOneClick = true }

    /** No to one-click is an answer too, so it is never asked again. */
    fun keepOneClickOff() {
        askOneClick = false
        if (prefs.oneClickUnanswered) { prefs.oneClick = false; onInfo(OneClickWords.OFF) }
    }

    /** On asks first; off never does. */
    fun pressOneClick() {
        if (!oneClick) { askOneClick = true; return }
        prefs.oneClick = false; oneClick = false
        onInfo(OneClickWords.OFF)
    }

    fun turnOneClickOn() {
        prefs.oneClick = true; oneClick = true; askOneClick = false
        onInfo(OneClickWords.ON)
    }

    fun setVolume(place: VolumePlacement) {
        if (model.volumePlacement != VolumePlacement.OFF) lastVolume = model.volumePlacement
        model.volumePlacement = place
        prefs.chartVolumePlacement = place.name.lowercase()
        changes++; model.touch()
    }

    /** Hidden is shown again where it was; off comes back where it last was. */
    fun flipVolume() {
        if (model.volumePlacement != VolumePlacement.OFF && model.isHidden(ChartHidden.VOLUME)) hide(ChartHidden.VOLUME, false)
        else setVolume(if (model.volumePlacement == VolumePlacement.OFF) lastVolume else VolumePlacement.OFF)
    }

    /** Everything shown and back in its usual place. Nothing is removed. */
    fun standard() {
        prefs.chartShow = ChartShown.allShown(prefs.chartShow)
        prefs.tradeBarPlace = null
        prefs.chartStudyBoxes = model.studyBoxes.keys.fold(prefs.chartStudyBoxes) { all, id -> ChartBoxStore.withStudy(all, id, null) }
        prefs.chartVolumeBox = ""
        model.studyBoxes = emptyMap(); model.volumeBox = null; model.selectedBox = null
        load()
        changes++; model.touch()
    }
}

/**
 * What is on the chart, one row each. A study with no place of its own to move
 * to has no place button, and an automatic layer that is drawn as part of a
 * larger study is only switched off in its settings.
 */
internal fun onChartRows(
    model: ChartModel,
    prefs: Prefs,
    parts: ChartParts,
    scripts: List<ActivePineChartScript>,
    failedScripts: Set<String>,
    compare: String?,
    compareFailed: Boolean,
    onCompareOff: () -> Unit,
    saveBox: (String, ChartBox?) -> Unit,
    turnOff: (String) -> Unit,
    onSettings: (String?) -> Unit,
    onScript: ((ActivePineChartScript) -> Unit)?,
): List<OnChart> = buildList {
    val places = model.studyPlaces.associateBy { it.id }
    fun placer(id: String): (() -> Unit)? {
        val at = places[id] ?: return null
        return {
            val back = if (id == ChartBoxStore.DOCKED_VOLUME) at.moved else at.box != null
            if (back) { saveBox(id, null); model.selectedBox = null }
            else {
                saveBox(id, ChartBox.first(model.studyBoxes.size))
                model.tool = null; model.crosshair = null; model.crosshairAnchor = null
                model.selectedBox = id
            }
            model.touch()
        }
    }
    fun hider(key: String): () -> Unit = { parts.hide(key, !model.isHidden(key)) }

    for (ind in model.indicators) {
        val key = ChartHidden.of(ind)
        add(OnChart(key, com.golddesk.mobile.chart.StudyValues.name(ind, model.studyValues), model.isHidden(key), hider(key), onRemove = {
            model.indicators = model.indicators.filterNot { it.id == ind.id }
            prefs.indicators = Indicator.serialise(model.indicators); model.touch()
        }, colour = model.colorOf(ind), onSettings = { onSettings(if (ind.kind == Indicator.BB) com.golddesk.mobile.chart.StudyTarget(com.golddesk.mobile.chart.StudyValues.BOLLINGER, ind.period).id else StudyKeys.of(ind)) }))
    }
    if (compare != null && compare != model.symbol) add(OnChart(ChartHidden.COMPARE, "Compare $compare", model.isHidden(ChartHidden.COMPARE), hider(ChartHidden.COMPARE),
        onRemove = onCompareOff, problem = if (compareFailed) "no prices right now" else null))
    if (model.volumePlacement != VolumePlacement.OFF) add(OnChart(ChartHidden.VOLUME, "Volume, ${model.volumePlacement.label.lowercase()}", model.isHidden(ChartHidden.VOLUME), hider(ChartHidden.VOLUME),
        onRemove = { parts.setVolume(VolumePlacement.OFF) }, placed = places[ChartBoxStore.DOCKED_VOLUME]?.moved == true, onPlace = placer(ChartBoxStore.DOCKED_VOLUME),
        placedWords = "Back to its standard place", onSettings = { onSettings(null) }))
    for (sub in model.subCharts) {
        val key = ChartHidden.of(sub)
        add(OnChart(key, model.nameOf(sub), model.isHidden(key), hider(key), onRemove = { turnOff(sub.kind) },
            problem = if (sub.kind in model.failedStudies) "cannot be drawn on these candles" else null,
            placed = places[sub.kind]?.box != null, onPlace = placer(sub.kind),
            onSettings = gearOf(model, com.golddesk.mobile.chart.StudyValues.targetOf(sub))?.let { k -> { onSettings(k) } }))
    }
    for (key in model.activeRustStudies.sorted()) {
        if (model.subCharts.any { it.kind == key }) continue
        add(OnChart(key, if (key == StudyDrawing.TPO) "TPO profile" else model.studyCatalogue.firstOrNull { it.key == key }?.let { it.name + com.golddesk.mobile.chart.StudyValues.suffix(key, model.studyCatalogue, model.studyValues) } ?: key, model.isHidden(key), hider(key),
            onRemove = { turnOff(key) }, problem = if (key in model.failedStudies) "cannot be drawn on these candles" else null,
            placed = places[key]?.box != null, onPlace = placer(key),
            onSettings = gearOf(model, com.golddesk.mobile.chart.StudyTarget(key))?.let { k -> { onSettings(k) } }))
    }
    for ((key, label) in Overlay.ALL) if (key in model.overlays) add(OnChart(key, label, model.isHidden(key), hider(key), onRemove = {
        model.overlays = model.overlays - key; prefs.overlays = model.overlays; model.touch()
    }, colour = Overlay.colorOf(key), onSettings = if (key == Overlay.LEVELS || key == Overlay.FVG || key == Overlay.IFVG) ({ onSettings(StudyKeys.ZONES) }) else null))
    if (model.levels.any) add(OnChart(ChartHidden.PERIOD_LEVELS, "Previous highs and lows", model.isHidden(ChartHidden.PERIOD_LEVELS), hider(ChartHidden.PERIOD_LEVELS), onRemove = {
        val next = model.levels.copy(day = false, week = false, month = false)
        model.levels = next; prefs.chartLevels = next; model.touch()
    }, colour = PeriodLevels.colorOf("day", model.levels), onSettings = { onSettings(StudyKeys.DAY) }))
    if (model.studies.orb.enabled) add(OnChart(StudyKeys.ORB, "Opening range", model.isHidden(StudyKeys.ORB), hider(StudyKeys.ORB), onRemove = {
        val next = model.studies.copy(orb = model.studies.orb.copy(enabled = false))
        model.studies = next; prefs.studySettings = next; model.touch()
    }, onSettings = { onSettings(StudyKeys.ORB) }))
    if (model.studies.oltg.enabled) add(OnChart(StudyKeys.OLTG, "OLTG levels", model.isHidden(StudyKeys.OLTG), hider(StudyKeys.OLTG), onRemove = {
        val next = model.studies.copy(oltg = model.studies.oltg.copy(enabled = false))
        model.studies = next; prefs.studySettings = next; model.touch()
    }, onSettings = { onSettings(StudyKeys.OLTG) }))
    for (sc in scripts) {
        val key = ChartHidden.script(sc.id)
        val off = !sc.enabled || model.isHidden(key)
        val pane = !(sc.overlay?.overlay ?: sc.overlayFlag)
        add(OnChart(key, sc.title, off, {
            parts.hide(key, false)
            if (off != sc.enabled) PineChartBus.toggle(sc.id, prefs)
        }, onRemove = { parts.hide(key, false); PineChartBus.remove(sc.id, prefs) }, script = true,
            problem = if (!off && sc.id in failedScripts) "could not be drawn" else null,
            placed = pane && places[ChartBoxStore.PINE]?.box != null, onPlace = if (pane) placer(ChartBoxStore.PINE) else null,
            onSettings = onScript?.let { open -> { open(sc) } }))
    }
}

/** What is on the chart, listed from the row above it. */
@Composable
internal fun ChartOnChart(model: ChartModel, parts: ChartParts, rows: List<OnChart>, onAdd: () -> Unit, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    // Taken off the chart by any road, a study forgets that it was hidden: put back on, it is drawn.
    val keys = rows.map { it.key }.toSet()
    var before by remember(model) { mutableStateOf<Set<String>?>(null) }
    LaunchedEffect(keys) {
        before?.minus(keys)?.forEach { parts.hide(it, false) }
        before = keys
    }
    OnChartList(rows, open, { open = it }, onAdd, modifier)
}

/** What the chart shows, switched from its ⋮ menu. */
internal fun chartShows(model: ChartModel, parts: ChartParts): List<ChartSwitch> = buildList {
    add(ChartSwitch("Buy and Sell", parts.barPlace != "hidden", parts::flipBar))
    add(ChartSwitch("Trades", model.shows(ChartShown.TRADES)) { parts.flip(ChartShown.TRADES) })
    add(ChartSwitch("Bid/ask", model.shows(ChartShown.QUOTES)) { parts.flip(ChartShown.QUOTES) })
    add(ChartSwitch("Volume", model.drawnVolume != VolumePlacement.OFF, parts::flipVolume))
    add(ChartSwitch("Crosshair", model.shows(ChartShown.CROSSHAIR)) { parts.flip(ChartShown.CROSSHAIR) })
    add(ChartSwitch("Magnet", model.magnet) { model.magnet = !model.magnet; model.touch() })
}

/** The quick panel with everything it can do from where it was opened. */
@Composable
internal fun ChartQuickPanel(
    at: Offset,
    model: ChartModel,
    parts: ChartParts,
    favourites: List<String>,
    canOrder: Boolean,
    onTab: (String) -> Unit,
    onOrder: (Boolean, Double) -> Unit,
    onAlert: (Double) -> Unit,
    onDismiss: () -> Unit,
) {
    // The price that was pressed, held while the panel is open and the chart moves on under it.
    val price = remember(at) { model.roundPrice(if (model.magnet) model.snappedPriceAt(at.x, at.y) else model.priceAt(at.y)) }
    val words = ChartOrder.price(price, model.spec.digits)
    QuickPanel(at, favourites.take(6), model.timeframe, onTimeframe = { model.timeframe = it }, actions = buildList {
        if (canOrder) {
            add(ChartSwitch("▲ Buy at $words", null) { onOrder(true, price) })
            add(ChartSwitch("▼ Sell at $words", null) { onOrder(false, price) })
        }
        add(ChartSwitch("Alert at $words", null) { onAlert(price) })
        add(ChartSwitch("Crosshair", null) {
            parts.show(ChartShown.CROSSHAIR, true)
            model.crosshairAnchor = null; model.crosshair = at.x to at.y
        })
        add(ChartSwitch("Draw", null) { onTab("Draw") })
        add(ChartSwitch("Studies", null) { onTab("Studies") })
        add(ChartSwitch(if (model.magnet) "Magnet on" else "Magnet off", model.magnet) { model.magnet = !model.magnet; model.touch() })
        add(ChartSwitch("Latest", null) { model.state.unlockPrice(); model.state.snapToLatest(); model.touch() })
        add(ChartSwitch("Fit", null) { model.state.unlockPrice(); model.touch() })
    }, onDismiss = onDismiss)
}

/** The Layout sheet, the order kinds and the 1-click question. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ChartPartsSheets(
    model: ChartModel,
    parts: ChartParts,
    session: CoreSession,
    stopRule: String?,
    charts: Int,
    onCharts: (Int) -> Unit,
    onEqualHeights: () -> Unit,
    onFullTicket: () -> Unit,
) {
    if (parts.layoutOpen) ModalBottomSheet(onDismissRequest = { parts.layoutOpen = false }) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp)) {
            Text("Layout", style = MaterialTheme.typography.titleLarge)
            SettingsSearch(SettingsIndex.page("Chart layout"), onLeave = { parts.layoutOpen = false }) {
            ChartLayout(
                barPlace = parts.barPlace, onBarPlace = parts::putBar, oneClick = parts.oneClick, onOneClick = parts::pressOneClick,
                charts = charts, maxCharts = SplitLayout.MAX_PANES, onCharts = onCharts, onEqualHeights = onEqualHeights,
                shows = model::shows, onShow = parts::show, volume = model.drawnVolume != VolumePlacement.OFF, onVolume = parts::flipVolume, onStandard = parts::standard,
            )
            }
        }
    }
    if (parts.orderKindsOpen) ModalBottomSheet(onDismissRequest = { parts.orderKindsOpen = false }) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp)) {
            Text("Place an order on the chart", style = MaterialTheme.typography.titleLarge)
            OrderKindsSheet(onPick = { buy, kind ->
                parts.orderKindsOpen = false; parts.wantedKind = kind
                // An order cannot be watched while orders are hidden.
                parts.show(ChartShown.TRADES, true)
                model.tool = null; model.pendingPoints = emptyList(); model.crosshair = null; model.bracketDraft = null; model.pendingEdit = null; model.selectedTicket = null
                model.orderDraft = null; model.orderSide = buy; model.touch()
            }, onFullTicket = { parts.orderKindsOpen = false; onFullTicket() })
        }
    }
    if (parts.askOneClick) OneClickDialog(accountWords(session), stopRule, onYes = parts::turnOneClickOn, onNo = parts::keepOneClickOff)
}

/** "Account 10000001 on Broker-Live · Real money", or "" until the broker has answered. */
internal fun accountWords(session: CoreSession): String = session.paper?.words ?:
    ArmWords.identity(session.state?.login, session.state?.server, session.state?.accountMode).takeIf { !it.connecting }?.line.orEmpty()

/** Puts the order down at the price pressed. Says so when that price makes it another kind than the one picked. */
internal fun startOrder(model: ChartModel, parts: ChartParts, session: CoreSession, defaults: QuickTradeDefaults, buy: Boolean, price: Double, wanted: String?, onInfo: (String) -> Unit) {
    model.orderSide = null
    if (!(model.bid > 0 && model.ask > 0)) { onInfo("Waiting for a live price."); return }
    parts.show(ChartShown.TRADES, true)
    val plan = if (defaults.mode == "lots") null else quickTradePlan(defaults, model.spec, session.state?.equity ?: 0.0, price, buy, false, session.state?.currency.orEmpty())
    // The size as it is set, or none: the order says why it cannot go, and nothing is moved into the market's range.
    val own = defaults.forMarket(model.spec)
    val lots = if (plan == null) own.lots else plan.volume
    (if (plan == null) own.clearedWords(model.spec) else plan.error)?.let { onInfo("$it.") }
    val draft = ChartOrder.new(model.symbol, buy, price, model.bid, model.ask, lots, model.spec.digits).copy(account = session.accountKey.orEmpty())
    model.bracketDraft = null; model.pendingEdit = null; model.selectedTicket = null
    model.orderDraft = draft
    if (wanted != null && wanted != draft.kind) onInfo("At that price it is a ${ChartOrder.words(draft).lowercase()}.")
    model.touch()
}

/** What stands over the chart while an order is being placed: the price to press, the order itself, or one still unanswered. */
@Composable
internal fun ChartOrderOverlay(model: ChartModel, parts: ChartParts, session: CoreSession, stopRule: String?, onInfo: (String) -> Unit, modifier: Modifier = Modifier) {
    val scope = rememberCoroutineScope()
    val account = session.accountKey
    val sending = remember(session) { ChartOrderSending(session) }
    var last by remember(session) { mutableStateOf(account) }
    // Another account: nothing drawn for the last one may be sent on this one.
    LaunchedEffect(account) {
        if (account != null && last != null && account != last) { model.orderDraft = null; model.orderSide = null; sending.refused = null }
        if (account != null) last = account
    }
    fun send(order: SentOrder) {
        scope.launch {
            when (val state = sending.send(order)) {
                null, is SendState.Refused, is SendState.Unknown -> Unit
                else -> { model.orderDraft = null; model.touch(); onInfo("${order.words}: ${state.words(session.paper != null)}") }
            }
        }
    }
    if (sending.waiting != null) { OrderWaitingCard(sending, onCheck = { sending.waiting?.let(::send) }, onLeave = { sending.drop(); model.orderDraft = null; model.touch() }, modifier); return }
    model.orderSide?.let { buy ->
        Surface(modifier, color = MaterialTheme.colorScheme.surface, shape = MaterialTheme.shapes.large, tonalElevation = 6.dp) {
            Row(Modifier.padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("${if (buy) "▲ Buy" else "▼ Sell"} ${parts.wantedKind}: press its price", style = MaterialTheme.typography.labelLarge)
                TextButton(onClick = { model.orderSide = null; model.touch() }, modifier = Modifier.heightIn(min = MinTap)) { Text("Cancel") }
            }
        }
        return
    }
    val draft = model.orderDraft ?: return
    val spec = session.state?.specs?.get(draft.symbol)
    val blocked = when {
        !session.connected -> "Your account is offline."
        spec == null -> if (session.paper != null) "Paper accounts have no live price for this market right now." else "Waiting for the broker’s details of this market."
        session.state?.engine?.armed != true -> "Trading is off. Arm this account first."
        model.quoteMs <= 0 || model.nowMs - model.quoteMs !in -5_000L..30_000L -> "Waiting for a live price."
        else -> null
    }
    OrderCard(
        session = session, draft = draft, bid = model.bid, ask = model.ask, spec = spec ?: model.spec,
        range = kotlin.math.abs(model.state.priceMax - model.state.priceMin), stopRule = stopRule, blocked = blocked, account = accountWords(session),
        currency = session.state?.currency.orEmpty(), sending = sending,
        onChange = { model.orderDraft = it; model.touch() },
        onSend = { spec?.let { send(newSentOrder(draft, it, marketName(draft.symbol))) } },
        onCancel = { model.orderDraft = null; model.touch() },
        modifier = modifier,
    )
}

/** The top of "Add to the chart": the member's own scripts, on the chart or not, and the way to more. */
@Composable
internal fun MyScripts(scripts: List<ActivePineChartScript>, parts: ChartParts, prefs: Prefs, onStudio: (() -> Unit)?, onMarketplace: (() -> Unit)?, onInfo: (String) -> Unit) {
    var delete by remember { mutableStateOf<com.golddesk.mobile.hub.SyncedPineChartScript?>(null) }
    val shelf = PineChartBus.shelf.toList()
    SectionTitle("My scripts")
    if (scripts.isEmpty() && shelf.isEmpty()) Hint("None yet. Write one, or take one from the marketplace.")
    for (sc in scripts) ScriptLine(sc.title, "Yours, on the chart") {
        TextButton(onClick = { parts.hide(ChartHidden.script(sc.id), false); PineChartBus.remove(sc.id, prefs) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Take off") }
    }
    for (sc in shelf) ScriptLine(sc.title, "Yours, not on the chart") {
        TextButton(onClick = { if (!PineChartBus.putBack(sc.id, prefs)) onInfo("The chart holds ${com.golddesk.mobile.hub.PineShelf.MAX} scripts. Take one off first.") },
            modifier = Modifier.heightIn(min = MinTap)) { Text("Put on") }
        TextButton(onClick = { delete = sc }, modifier = Modifier.heightIn(min = MinTap)) { Text("Delete for good") }
    }
    onStudio?.let { SettingsLink("Write or paste a script", "Pine Studio", onClick = it) }
    onMarketplace?.let { SettingsLink("From the marketplace", "Scripts other people share", onClick = it) }
    delete?.let { sc ->
        AlertDialog(
            onDismissRequest = { delete = null },
            title = { Text("Delete ${sc.title} for good?") },
            text = { Text("It goes from My scripts on every device. This cannot be undone.") },
            confirmButton = { TextButton(onClick = { PineChartBus.deleteForGood(sc.id, prefs); delete = null }) { Text("Delete for good") } },
            dismissButton = { TextButton(onClick = { delete = null }) { Text("Keep it") } },
        )
    }
}

@Composable
private fun ScriptLine(title: String, line: String, actions: @Composable () -> Unit) = Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
        Text(title, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    actions()
}
