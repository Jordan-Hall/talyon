package com.golddesk.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartCanvas
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.ChartPane
import com.golddesk.mobile.chart.SplitLayout
import com.golddesk.mobile.chart.historyLoads
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.Markets
import java.util.Locale

/**
 * The chart area split into [SplitLayout.panes], stacked, with a divider to
 * drag between each pair. One pane is a plain chart, drawn exactly as before.
 * The trading pane wears the accent outline so it is clear which chart the
 * order bar and ticket belong to.
 */
@Composable
internal fun ChartPanes(
    layout: SplitLayout,
    modifier: Modifier,
    onResize: (divider: Int, fraction: Float) -> Unit,
    pane: @Composable (index: Int, modifier: Modifier) -> Unit,
) {
    if (layout.panes.size == 1) {
        pane(0, modifier)
        return
    }
    if (layout.panes.size == 4) {
        // 2×2 synced multi-chart grid (ideal for landscape, tablets, and multi-market desks)
        Column(modifier.fillMaxSize()) {
            for (row in 0..1) {
                Row(Modifier.weight(1f).fillMaxWidth()) {
                    for (col in 0..1) {
                        val idx = row * 2 + col
                        val outline = if (idx == layout.focus) Modifier.border(1.5.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.8f)) else Modifier.border(0.5.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.4f))
                        pane(idx, Modifier.weight(1f).fillMaxSize().then(outline))
                    }
                }
            }
        }
        return
    }
    BoxWithConstraints(modifier) {
        val height = constraints.maxHeight.toFloat().coerceAtLeast(1f)
        Column(Modifier.fillMaxSize()) {
            for (i in layout.panes.indices) {
                val outline = if (i == layout.focus) Modifier.border(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.7f)) else Modifier
                pane(i, Modifier.weight(layout.weights[i]).fillMaxWidth().then(outline))
                if (i < layout.panes.lastIndex) {
                    val drag = rememberDraggableState { dy -> onResize(i, dy / height) }
                    Box(
                        Modifier.fillMaxWidth().height(16.dp).background(MaterialTheme.colorScheme.surface)
                            .draggable(drag, Orientation.Vertical),
                        contentAlignment = Alignment.Center,
                    ) {
                        Box(Modifier.width(36.dp).height(4.dp).background(MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(2.dp)))
                    }
                }
            }
        }
    }
}

/**
 * A chart that is only watched: price, candles and its own market and
 * timeframe, nothing to trade from. It never shows trade lines, so nothing on
 * it can move a stop, and it loads no drawings, markup or studies, so a second
 * or third chart costs one bar request and the live bars the engine already
 * sends. A tap anywhere on it makes it the trading pane.
 */
@Composable
internal fun WatchPane(
    session: CoreSession,
    pane: ChartPane,
    choices: List<String>,
    markets: Markets,
    lineChart: Boolean,
    onPane: (ChartPane) -> Unit,
    onFocus: () -> Unit,
    onError: (Throwable) -> Unit,
    modifier: Modifier,
    linkedTime: Long? = null,
    onCrosshairTime: (Long?) -> Unit = {},
    /** What the Layout sheet turned off; it holds for every chart on screen. */
    switchedOff: Set<String> = emptySet(),
) {
    val tfSeconds = com.golddesk.mobile.chart.Timeframes.seconds(pane.timeframe)
    val model = remember(session, pane) {
        ChartModel(tfSeconds).also { it.symbol = pane.symbol; it.timeframe = pane.timeframe; it.lineChart = lineChart }
    }
    // The shared moment: shown here when another pane holds the crosshair,
    // published from here when this one does.
    LaunchedEffect(model, switchedOff) { model.switchedOff = switchedOff; model.touch() }
    LaunchedEffect(model, linkedTime) { model.linkedTime = linkedTime; model.touch() }
    LaunchedEffect(model) {
        snapshotFlow { model.crosshair?.let { com.golddesk.mobile.chart.CrosshairLink.timeAt(model, it.first) } }.collect(onCrosshairTime)
    }
    var loading by remember(model) { mutableStateOf(true) }
    LaunchedEffect(model) {
        // Asked again when the broker link comes up, as the trading pane is.
        try {
            historyLoads(snapshotFlow { session.brokerReady }, want = 300,
                fetch = { com.golddesk.mobile.data.ChartBars.load(session.client, pane.symbol, pane.timeframe, 300) },
                onError = { loading = false; onError(it) },
            ).collect { loading = false; model.resetSeries(tfSeconds, it) }
        } finally {
            loading = false
        }
    }
    LaunchedEffect(model) {
        session.bars.collect { (sym, tf, bar) -> if (sym == pane.symbol && tf == pane.timeframe) model.upsertBar(bar) }
    }
    LaunchedEffect(model) {
        while (true) {
            model.nowMs = System.currentTimeMillis(); model.touch()
            com.golddesk.mobile.engine.visibleDelay(1_000)
        }
    }
    val quote = session.quotes[pane.symbol]
    LaunchedEffect(model, quote) {
        model.bid = quote?.bid ?: 0.0; model.ask = quote?.ask ?: 0.0; model.quoteMs = quote?.timeMs ?: 0L
        model.touch()
    }
    LaunchedEffect(model, session.state) {
        model.spec = session.state?.specs?.get(pane.symbol) ?: CoreSpec(tickValue = 0.0)
        model.serverOffsetSeconds = session.state?.serverUtcOffsetSeconds ?: 0L
    }

    val slop = LocalViewConfiguration.current.touchSlop
    Box(modifier.background(MaterialTheme.colorScheme.background)) {
        ChartCanvas(
            model = model,
            // Watched, not consumed: the chart still pans and zooms, and a
            // tap that goes nowhere hands this pane the order bar. On the
            // chart only, so opening this pane's menus does not.
            modifier = Modifier.pointerInput(onFocus) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    val up = waitForUpOrCancellation(PointerEventPass.Initial) ?: return@awaitEachGesture
                    if ((up.position - down.position).getDistance() < slop && up.uptimeMillis - down.uptimeMillis < 400) onFocus()
                }
            },
            onDrawingChanged = {},
            onDrawingCreated = {},
            onTradeLineDragged = { _, _ -> },
            onNeedOlder = {},
        )
        val axisInset = with(LocalDensity.current) { model.state.priceAxisPx.toDp() } + 4.dp
        Row(Modifier.align(Alignment.TopStart).padding(end = axisInset), verticalAlignment = Alignment.CenterVertically) {
            var symMenu by remember { mutableStateOf(false) }
            Box {
                TextButton(onClick = { symMenu = true }, contentPadding = PaddingValues(horizontal = 6.dp), modifier = Modifier.heightIn(min = MinTap)) {
                    Text(markets.label(pane.symbol), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface, maxLines = 1)
                    Icon(Icons.Filled.ArrowDropDown, null, tint = MaterialTheme.colorScheme.primary)
                }
                DropdownMenu(expanded = symMenu, onDismissRequest = { symMenu = false }) {
                    choices.forEach { sym -> DropdownMenuItem(text = { Text(markets.label(sym)) }, onClick = { symMenu = false; onPane(pane.copy(symbol = sym)) }) }
                }
            }
            var tfMenu by remember { mutableStateOf(false) }
            Box {
                TextButton(onClick = { tfMenu = true }, contentPadding = PaddingValues(horizontal = 6.dp), modifier = Modifier.heightIn(min = MinTap)) {
                    Text(pane.timeframe, style = MaterialTheme.typography.titleSmall, maxLines = 1)
                }
                DropdownMenu(expanded = tfMenu, onDismissRequest = { tfMenu = false }) {
                    TIMEFRAMES.forEach { tf -> DropdownMenuItem(text = { Text(tf) }, onClick = { tfMenu = false; onPane(pane.copy(timeframe = tf)) }) }
                }
            }
            val d = model.spec.digits
            Text(
                if (model.bid > 0) String.format(Locale.UK, "%.${d}f", model.bid) else "no price",
                style = MaterialTheme.typography.labelLarge, maxLines = 1, softWrap = false,
                color = if (model.bid > 0) MaterialTheme.colorScheme.onSurface else WarnAmber,
            )
            // A price that stopped arriving looks like a quiet market; say which.
            val ageMs = if (model.quoteMs > 0) model.nowMs - model.quoteMs else 0L
            if (model.bid > 0 && ageMs > 60_000) Text(
                "  " + stale(ageMs) + " old",
                style = MaterialTheme.typography.labelSmall, color = WarnAmber, maxLines = 1, softWrap = false,
            )
        }
        if (loading) Text("Loading…", Modifier.align(Alignment.Center), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
