package com.golddesk.mobile.ui

import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.provider.Settings
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.ui.platform.testTag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowLeft
import androidx.compose.material.icons.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Layers
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.golddesk.mobile.chart.BarSeries
import com.golddesk.mobile.chart.ChartState
import com.golddesk.mobile.chart.MarkKind
import com.golddesk.mobile.chart.MarketStructure
import com.golddesk.mobile.chart.MarketStructureEvent
import com.golddesk.mobile.chart.PositionTool
import com.golddesk.mobile.chart.Replay
import com.golddesk.mobile.chart.ReviewFocus
import com.golddesk.mobile.chart.REVIEW_LEGEND
import com.golddesk.mobile.chart.ReviewScene
import com.golddesk.mobile.chart.replayWhere
import com.golddesk.mobile.chart.ReviewWindow
import com.golddesk.mobile.chart.ReviewWindows
import com.golddesk.mobile.chart.ShownFocus
import com.golddesk.mobile.chart.Timeframes
import com.golddesk.mobile.chart.TradeReview
import com.golddesk.mobile.chart.niceTimeStep
import com.golddesk.mobile.chart.placeMarks
import com.golddesk.mobile.chart.priceAxisTicks
import com.golddesk.mobile.chart.reviewBars
import com.golddesk.mobile.chart.reviewSubline
import com.golddesk.mobile.chart.sliderFraction
import com.golddesk.mobile.chart.timeAxisTicks
import com.golddesk.mobile.data.ChartBars
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.engine.EngineNative
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Fetches candles for a review: symbol, timeframe, how many, and strictly before which time (seconds). */
typealias ReviewBarLoader = suspend (symbol: String, timeframe: String, count: Int, before: Long) -> List<CoreBar>

/** This phone's engine: the desk's history from the hub with the phone's newest bars (see ChartBars). */
fun engineReviewBars(engine: CoreClient): ReviewBarLoader = { s, tf, n, before -> ChartBars.load(engine, s, tf, n, before) }

/** The hub's market bars alone, for a member without a desk on this phone. */
fun hubReviewBars(hub: HubSession): ReviewBarLoader = { s, tf, n, before -> hub.client.marketBars(s, tf, n, before) }

private sealed interface ReviewLoad {
    data object Loading : ReviewLoad
    data class Failed(val message: String) : ReviewLoad
    class Ready(
        val window: ReviewWindow, val bars: List<CoreBar>, val events: List<MarketStructureEvent>,
        val focus: List<ReviewFocus>, val studyNote: String?,
    ) : ReviewLoad
}

/** What the gallery pins for a screenshot: where the replay stands and how far a new mark has come in. */
internal data class ReviewPin(val cursor: Int, val animation: Float? = null)

/**
 * A closed trade on the chart at the time it was taken, with a replay.
 *
 * The trade is a position tool: a green block from the entry to the target,
 * a red one to the stop, its edge stepping where the stop moved. Around it
 * only the few marks that explain the trade (gd-core market_review): the
 * liquidity, the nearest support and resistance, the break that mattered.
 * A mark appears on the candle it became known, never earlier, and a new
 * one comes in with a short caption saying what changed.
 *
 * Read only: nothing here can place, change or close an order.
 */
@Composable
fun TradeReviewDialog(review: TradeReview, title: String, digits: Int, loadBars: ReviewBarLoader?, onClose: () -> Unit) =
    FullPage(title, onClose) { TradeReviewContent(review, title, digits, loadBars, onClose) }

@Composable
internal fun TradeReviewContent(
    review: TradeReview, title: String, digits: Int, loadBars: ReviewBarLoader?, onClose: () -> Unit,
    pin: ReviewPin? = null, initialTimeframe: String? = null,
) {
    var timeframe by remember(review.symbol, review.openTime) {
        mutableStateOf(initialTimeframe ?: ReviewWindows.defaultTimeframe(review.openTime, review.closeTime))
    }
    var load by remember(review.symbol, review.openTime) { mutableStateOf<ReviewLoad>(ReviewLoad.Loading) }
    var layers by remember { mutableStateOf(ReviewLayers()) }
    var legend by remember { mutableStateOf(false) }
    // Broker history can take half a minute. This waits in a coroutine that
    // holds no lock and is cancelled when the review closes or the
    // timeframe changes; the screen stays live meanwhile. Callers build a new
    // loader on every recomposition (History recomposes on each account
    // tick), so the effect keys on whether there is one, not on which.
    val loader by rememberUpdatedState(loadBars)
    LaunchedEffect(review.symbol, review.openTime, review.closeTime, timeframe, loadBars == null) {
        load = ReviewLoad.Loading
        val fetch = loader
        if (fetch == null) {
            load = ReviewLoad.Failed("Prices need this phone's desk running or a hub sign-in.")
            return@LaunchedEffect
        }
        val window = ReviewWindows.window(timeframe, review.openTime, review.closeTime)
        load = try {
            val bars = reviewBars(fetch(review.symbol, timeframe, window.count, window.before))
            if (bars.isEmpty()) ReviewLoad.Failed("No $timeframe prices for ${review.symbol} around this trade.")
            else withContext(Dispatchers.Default) { structureFor(window, bars, review, digits) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            ReviewLoad.Failed("Prices did not load: ${e.message ?: "no reason given"}.")
        }
    }
    Column(Modifier.fillMaxSize().padding(horizontal = Space.s, vertical = Space.xs)) {
        // Back, what was traded and at what prices, then what it made and how long it took.
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().semantics(mergeDescendants = false) { contentDescription = title }) {
            IconButton(onClick = onClose, modifier = Modifier.size(ChartToolbarLayout.ICON.dp, MinTap).semantics { contentDescription = "Close the replay" }) {
                Icon(Icons.Filled.Close, null)
            }
            Column(Modifier.weight(1f)) {
                Text(
                    (if (review.isBuy) "▲ Buy " else "▼ Sell ") + review.symbol, style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(reviewSubline(review, digits), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Column(horizontalAlignment = Alignment.End, modifier = Modifier.padding(start = Space.s)) {
                review.net?.let { net ->
                    Text(
                        com.golddesk.mobile.chart.ReviewScene.money(net, review.currency), style = MaterialTheme.typography.titleSmall,
                        color = if (net >= 0.0) ProfitGreen else LossRed, maxLines = 1, softWrap = false,
                    )
                }
                val held = heldFor(review.openTime, review.closeTime)
                if (held.isNotEmpty()) Text(held, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, softWrap = false,
                    modifier = Modifier.semantics { contentDescription = "Held $held" })
            }
            ReviewMenu(layers, onChange = { layers = it }, onLegend = { legend = true })
        }
        when (val l = load) {
            ReviewLoad.Loading -> Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    CircularProgressIndicator()
                    Text("Loading $timeframe prices. Broker history can take up to half a minute.", style = MaterialTheme.typography.bodySmall)
                }
            }
            is ReviewLoad.Failed -> Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
                Text(l.message, style = MaterialTheme.typography.bodyMedium)
            }
            is ReviewLoad.Ready -> ReplayView(review, l, digits, layers, timeframe, { timeframe = it }, pin, Modifier.fillMaxWidth().weight(1f))
        }
    }
    if (legend) AlertDialog(
        onDismissRequest = { legend = false },
        confirmButton = { TextButton(onClick = { legend = false }) { Text("Got it") } },
        title = { Text("Reading the replay") },
        // The legend is longer than a small screen: it scrolls rather than being cut off.
        text = { Text(REVIEW_LEGEND, style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.heightIn(max = 360.dp).verticalScroll(androidx.compose.foundation.rememberScrollState())) },
    )
}

/** What can be drawn beside the trade. All off at first: the trade and the marks that explain it are the picture. */
internal data class ReviewLayers(
    val ema: Boolean = false,
    val vwap: Boolean = false,
    val swings: Boolean = false,
    val orderBlocks: Boolean = false,
    val allBreaks: Boolean = false,
)

/** Everything that is not playing the trade: extra lines to draw, and what the marks mean. */
@Composable
private fun ReviewMenu(layers: ReviewLayers, onChange: (ReviewLayers) -> Unit, onLegend: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { open = true }, modifier = Modifier.size(ChartToolbarLayout.ICON.dp, MinTap).semantics { contentDescription = "What to show" }) {
            Icon(Icons.Filled.Layers, null, tint = if (layers != ReviewLayers()) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            val rows: List<Triple<String, Boolean, (ReviewLayers) -> ReviewLayers>> = listOf(
                Triple("EMA 20 and 50", layers.ema) { l -> l.copy(ema = !l.ema) },
                Triple("Session VWAP", layers.vwap) { l -> l.copy(vwap = !l.vwap) },
                Triple("Swing highs and lows", layers.swings) { l -> l.copy(swings = !l.swings) },
                Triple("Order blocks", layers.orderBlocks) { l -> l.copy(orderBlocks = !l.orderBlocks) },
                Triple("Every BOS and CHoCH", layers.allBreaks) { l -> l.copy(allBreaks = !l.allBreaks) },
            )
            // Stays open, so several can be switched in one go.
            for ((text, on, flip) in rows) DropdownMenuItem(
                text = { Text((if (on) "✓ " else "    ") + text) }, onClick = { onChange(flip(layers)) },
                modifier = Modifier.semantics { contentDescription = text + if (on) ", shown" else ", hidden" },
            )
            androidx.compose.material3.HorizontalDivider()
            DropdownMenuItem(text = { Text("What the marks mean") }, onClick = { open = false; onLegend() })
        }
    }
}

/**
 * The shared Rust study, off the main thread: the trade's marks when the
 * entry is in the window, else the plain structure. A missing engine leaves
 * the trade on its own.
 */
private fun structureFor(window: ReviewWindow, bars: List<CoreBar>, review: TradeReview, digits: Int): ReviewLoad.Ready {
    fun ready(events: List<MarketStructureEvent>, focus: List<ReviewFocus>, note: String?) = ReviewLoad.Ready(window, bars, events, focus, note)
    if (!EngineNative.available()) return ready(emptyList(), emptyList(), "Market structure needs the app's native engine, which this build does not have.")
    val times = LongArray(bars.size) { bars[it].time }
    val tool = PositionTool.of(review, times, bars.size, window.tfSeconds, digits)
    var note: String? = null
    if (tool != null) {
        try {
            val s = ReviewScene.decode(EngineNative.reviewStructure(ReviewScene.request(bars, review.isBuy, tool.entryIndex, tool.exitIndex, review.entry, digits)))
            return ready(s.events, s.focus, null)
        } catch (e: LinkageError) {
            note = "This build's engine predates the trade's key levels; update the app to see them."
        } catch (e: Exception) {
            note = "The trade's key levels could not be read: ${e.message ?: "no reason given"}."
        }
    }
    return try {
        ready(MarketStructure.decode(EngineNative.marketStructure(MarketStructure.request(bars))), emptyList(), note)
    } catch (e: LinkageError) {
        ready(emptyList(), emptyList(), "This build's engine predates market structure; update the app to see it.")
    } catch (e: Exception) {
        ready(emptyList(), emptyList(), "Market structure could not be read: ${e.message ?: "no reason given"}.")
    }
}

/** Price decimals when no broker spec is at hand (a journal entry): read from the entry price. */
internal fun reviewDigits(price: Double): Int {
    if (!price.isFinite()) return 2
    val text = java.math.BigDecimal.valueOf(price).stripTrailingZeros().toPlainString()
    return text.substringAfter('.', "").length.coerceIn(2, 5)
}

// The position tool's zones are profit and loss (ProfitGreen, LossRed): green
// and red, or blue and orange on the colour-blind palette, each labelled so
// the words carry it where the colour does not.
private val LIQUIDITY = Color(0xFFB794F6)

@Composable
private fun ReplayView(
    review: TradeReview, ready: ReviewLoad.Ready, digits: Int, layers: ReviewLayers,
    timeframe: String, onTimeframe: (String) -> Unit, pin: ReviewPin?, modifier: Modifier,
) {
    val tf = ready.window.tfSeconds
    val full = remember(ready) { BarSeries(tf).apply { replaceAll(ready.bars) } }
    val shown = remember(ready) { BarSeries(tf) }
    val state = remember(ready) { ChartState(shown) }
    val marks = remember(ready, review.marks) { placeMarks(review.marks, full.times, full.size, tf) }
    val tool = remember(ready, review) { PositionTool.of(review, full.times, full.size, tf, digits) }
    // Opens on the whole trade, marked up; Play goes back to before the entry.
    var replay by remember(ready) {
        val base = Replay.over(full.times, full.size, ready.window.replayFrom)
        mutableStateOf(pin?.let { base.scrub(it.cursor) } ?: base.showAll())
    }
    var previous by remember(ready) { mutableIntStateOf(replay.cursor) }
    var frame by remember(ready) { mutableIntStateOf(0) }
    val fitted = remember(ready) { booleanArrayOf(false) }
    // The cursor the view was last framed for: smoothly follows while autoFollow is on,
    // and yields immediately when the user pans/zooms manually (the pill snaps back).
    val framedFor = remember(ready) { intArrayOf(-1) }
    var autoFollow by remember(ready) { mutableStateOf(true) }
    var showLearning by remember(ready) { mutableStateOf(false) }
    val learning = remember(ready, review, tool) {
        com.golddesk.mobile.chart.ReplayLearning.analyze(ready.bars, review, tool?.entryIndex, tool?.exitIndex, ready.events, digits)
    }
    val ema20 = remember(ready) { com.golddesk.mobile.chart.ReplayLearning.emaSeries(ready.bars, ready.bars.size, 20) }
    val ema50 = remember(ready) { com.golddesk.mobile.chart.ReplayLearning.emaSeries(ready.bars, ready.bars.size, 50) }
    val vwap = remember(ready) { com.golddesk.mobile.chart.ReplayLearning.sessionVwapSeries(ready.bars, ready.bars.size) }
    val context = LocalContext.current
    val reducedMotion = remember { Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
    val arrival = remember(ready) { Animatable(1f) }
    var arrived by remember(ready) { mutableStateOf<List<ReviewFocus>>(emptyList()) }
    var caption by remember(ready) { mutableStateOf<ReviewFocus?>(null) }
    // The last caption stays drawn while it fades out.
    var lastCaption by remember(ready) { mutableStateOf<ReviewFocus?>(null) }
    LaunchedEffect(ready, replay.cursor) {
        shown.replaceAll(ready.bars.subList(0, replay.cursor))
        state.onSeriesChanged()
        val came = if (pin?.animation != null && replay.cursor == pin.cursor) ready.focus.filter { it.knownAt == pin.cursor - 1 }
            else ReviewScene.arrived(ready.focus, previous, replay.cursor)
        previous = replay.cursor
        frame++
        if (came.isNotEmpty()) {
            arrived = came
            caption = came.last()
            lastCaption = came.last()
            when {
                pin?.animation != null -> arrival.snapTo(pin.animation)
                reducedMotion -> arrival.snapTo(1f)
                else -> { arrival.snapTo(0f); arrival.animateTo(1f, tween(ReviewScene.ANIMATION_MS.toInt())) }
            }
        }
    }
    // The caption stays a moment, shorter at higher speeds; a pinned one stays.
    LaunchedEffect(caption, replay.speed) {
        if (caption == null || pin?.animation != null) return@LaunchedEffect
        delay(max(900L, ReviewScene.CAPTION_MS / max(1, replay.speed / 2)))
        caption = null
    }
    LaunchedEffect(ready, replay.playing, replay.speed) {
        while (replay.playing) {
            delay(replay.intervalMs)
            replay = replay.tick()
        }
    }
    val density = LocalDensity.current
    val paint = remember { Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = with(density) { 10.sp.toPx() }; typeface = Typeface.DEFAULT_BOLD } }
    val axisPaint = remember { Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = with(density) { 9.5.sp.toPx() }; typeface = Typeface.MONOSPACE } }
    val timeFmt = remember { SimpleDateFormat("HH:mm", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }
    val dayFmt = remember { SimpleDateFormat("dd MMM", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }
    val stampFmt = remember { SimpleDateFormat("dd MMM HH:mm", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }
    val focusShown = ReviewScene.shown(ready.focus, replay.cursor)

    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Box(Modifier.fillMaxWidth().weight(1f)) {
            Canvas(
                Modifier.fillMaxSize().clipToBounds()
                    .semantics { contentDescription = "${review.symbol} replay chart, candle ${replay.cursor} of ${replay.total}" }
                    .pointerInput(ready) {
                        detectTransformGestures { centroid, pan, zoom, _ ->
                            if (zoom != 1f || kotlin.math.abs(pan.x) > 2f || kotlin.math.abs(pan.y) > 2f) {
                                autoFollow = false
                            }
                            if (zoom != 1f) state.zoom(zoom, centroid.x)
                            // Mostly sideways moves through time; mostly up or down
                            // moves the prices, to reach a stop or target off screen.
                            if (kotlin.math.abs(pan.y) > kotlin.math.abs(pan.x)) state.panPrice(pan.y)
                            else if (pan.x != 0f) state.pan(pan.x)
                            frame++
                        }
                    },
            ) {
                @Suppress("UNUSED_VARIABLE") val redraw = frame
                val t = arrival.value
                state.priceAxisPx = axisPaint.measureText("0".repeat(6 + digits) + ".") + 12f
                state.timeAxisPx = axisPaint.textSize + 12f
                if (state.widthPx != size.width || state.heightPx != size.height) state.setSize(size.width, size.height)
                if (shown.size > 0 && autoFollow && framedFor[0] != replay.cursor) {
                    // Trade-centred framing when viewing the completed trade so short trades are
                    // crisp and centred instead of jammed into the right edge; smooth auto-follow while playing.
                    if (replay.cursor >= replay.total && !replay.playing) {
                        val f = ReplayFraming.tradeFrame(replay.start, tool?.entryIndex, tool?.exitIndex, replay.total)
                        state.frame(f.first, f.width)
                    } else {
                        val span = if (fitted[0]) state.barsVisible.coerceIn(24.0, 72.0) else 38.0
                        val ahead = 8.0
                        val first = max(0.0, replay.cursor - (span - ahead))
                        state.frame(first, span)
                    }
                    framedFor[0] = replay.cursor
                    fitted[0] = true
                }
                val revealed = shown.size
                val entryShown = tool != null && revealed > tool.entryIndex
                state.autoscale()
                // The entry always joins the scale; a stop or target far from the candles would
                // flatten them, so it stays off the scale and its words are pinned to the edge.
                if (entryShown && tool != null) {
                    val levels = ReplayFraming.scaled(tool.entry, listOfNotNull(tool.target) + tool.stops.map { it.second },
                        state.priceMin, state.priceMax, ReplayFraming.reach(state.priceMin, state.priceMax),
                        following = replay.cursor < replay.total)
                    if (levels.isNotEmpty()) state.include(levels.min(), levels.max())
                }
                // Marks near price stay in view too (the liquidity ahead); one far away would
                // flatten every candle, so it is left off the scale.
                val reach = ReplayFraming.reach(state.priceMin, state.priceMax)
                val (viewLo, viewHi) = state.priceMin to state.priceMax
                for (sf in focusShown) if (sf.focus.price in (viewLo - reach)..(viewHi + reach)) state.include(sf.focus.price, sf.focus.price)
                drawAxes(state, axisPaint, digits, timeFmt, dayFmt)
                clipRect(right = state.plotWidth, bottom = state.plotHeight) {
                    if (entryShown && tool != null) drawPositionBlocks(state, tool, revealed)
                    if (layers.ema) {
                        drawContextSeries(state, ema20, revealed, Color(0xFF58A6FF), 1.5f)
                        drawContextSeries(state, ema50, revealed, Color(0xFFD29922), 1.5f)
                    }
                    if (layers.vwap) {
                        drawContextSeries(state, vwap, revealed, Color(0xFFBC8CFF), 1.8f, dashed = true)
                    }
                    drawReviewCandles(state)
                    drawLayers(state, MarketStructure.known(ready.events, revealed), layers, paint)
                    // Share one collision list so trade marks (Exit/Entry/SL/TP) always take priority
                    // over background structure labels, and no label ever clips into the price axis.
                    val placed = mutableListOf<ReplayFraming.Box>()
                    drawTradeMarks(state, review, tool, marks.filter { it.index < revealed }, paint, density.density, placed)
                    if (entryShown && tool != null) drawPositionLabels(state, tool, revealed, paint, density.density, placed)
                    drawFocus(state, focusShown, arrived, t, paint, density.density, placed)
                }
                if (entryShown && tool != null) drawPriceAxisBadges(state, tool, revealed, axisPaint, digits)
            }
            // Floating pill back to the trade (top left, only shown after user pans/zooms away — never overlaps the price axis)
            if (!autoFollow) {
                Surface(
                    onClick = { autoFollow = true; framedFor[0] = -1; frame++ },
                    shape = RoundedCornerShape(Radius.pill),
                    color = MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.94f),
                    border = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.primary),
                    modifier = Modifier.align(Alignment.TopStart).padding(top = 6.dp, start = 8.dp),
                ) {
                    Text(
                        "↻ Centre the trade",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                    )
                }
            }
            // What just changed, in words, at the top of the chart.
            // It comes in with the new mark and fades out when its time is up.
            val shownCaption by animateFloatAsState(if (caption != null) 1f else 0f, tween(if (reducedMotion) 0 else 300), label = "caption")
            val c = lastCaption
            if (c != null && shownCaption > 0f) {
                val k = min(shownCaption, arrival.value)
                Box(Modifier.align(Alignment.TopCenter).padding(top = Space.xs).graphicsLayer { alpha = k; translationY = (1f - k) * -12.dp.toPx() }) {
                    CaptionChip(c)
                }
            }
        }
        StatusLine(replay, full, tool, stampFmt)
        ScrubBar(replay.cursor, replay.total, tool) { autoFollow = true; replay = replay.scrub(it).pause() }
        tool?.let { t ->
            ReviewSteps(ReviewStep.of(t, replay.total), ReviewStep.at(replay.cursor, t)) { step ->
                autoFollow = true; replay = replay.scrub(step.cursor(t, replay.total)).pause()
            }
        }
        ControlsRow(
            replay, timeframe,
            onRestart = { autoFollow = true; replay = replay.restart() },
            onBack = { autoFollow = true; replay = replay.stepBack() },
            onToggle = { autoFollow = true; replay = replay.toggle() },
            onNext = { autoFollow = true; replay = replay.stepForward() },
            onSpeed = { replay = replay.withSpeed(it) },
            onTimeframe = onTimeframe,
        )
        // What the trade teaches, once it is over: one line, and the rest when asked.
        if (learning != null && !replay.playing && (tool == null || ReviewStep.at(replay.cursor, tool) >= ReviewStep.EXIT)) Surface(
            onClick = { showLearning = !showLearning },
            modifier = Modifier.fillMaxWidth().testTag("replay-lesson").semantics { stateDescription = if (showLearning) "Open" else "Closed" },
            color = MaterialTheme.colorScheme.surfaceContainerLow, shape = RoundedCornerShape(Radius.control),
        ) {
            Column(Modifier.heightIn(max = 220.dp).verticalScroll(androidx.compose.foundation.rememberScrollState()).padding(horizontal = Space.m, vertical = Space.s)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(learning.lesson, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface,
                        maxLines = if (showLearning) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    Text(if (showLearning) " ▴" else " ▾", color = MaterialTheme.colorScheme.primary)
                }
                if (showLearning && learning.missedSetups.isNotEmpty()) {
                    Text("Other set-ups in this window", style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(top = Space.s))
                    for (m in learning.missedSetups) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("${m.label}, ran ${String.format(Locale.UK, "%.${digits}f", m.followThroughPts)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                        TextButton(onClick = { autoFollow = true; showLearning = false; replay = replay.scrub(m.index + 1).pause() }, modifier = Modifier.heightIn(min = MinTap)) { Text("Show") }
                    }
                }
            }
        }
        // The notes scroll rather than being cut off, and never squeeze the chart away.
        if (ready.studyNote != null || ready.window.truncated) {
            Column(Modifier.fillMaxWidth().heightIn(max = 72.dp).verticalScroll(androidx.compose.foundation.rememberScrollState()).testTag("replay-notes")) {
                ready.studyNote?.let { Hint(it) }
                if (ready.window.truncated) Hint("This trade is longer than ${ReviewWindows.MAX_BARS} ${ready.window.timeframe} candles, so its start is cut off. Choose a longer timeframe.")
            }
        }
    }
}

private fun focusColour(f: ReviewFocus): Color = when (f.kind) {
    "bos", "choch" -> if (f.bullish) Palette.up else Palette.down
    "liquidity", "sweep" -> LIQUIDITY
    else -> Palette.axisText
}

@Composable
private fun CaptionChip(f: ReviewFocus) {
    Row(
        Modifier.clip(RoundedCornerShape(50)).background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.94f))
            .padding(horizontal = Space.m, vertical = 6.dp)
            .semantics { liveRegion = LiveRegionMode.Polite; contentDescription = f.caption },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(8.dp).clip(RoundedCornerShape(50)).background(focusColour(f)))
        Spacer(Modifier.size(Space.s))
        Text(f.caption, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurface, maxLines = 1)
    }
}

@Composable
private fun StatusLine(replay: Replay, full: BarSeries, tool: PositionTool?, fmt: SimpleDateFormat) {
    val at = if (replay.cursor in 1..full.size) fmt.format(Date(full.times[replay.cursor - 1] * 1000)) else ""
    val where = replayWhere(replay.cursor, tool)
    val text = if (at.isEmpty()) where else "$at · $where"
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.xs),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** "35m", "6h 3m", "2d 4h"; "" when it is not known. */
internal fun heldFor(openTime: Long, closeTime: Long): String {
    val secs = closeTime - openTime
    if (secs <= 0L) return ""
    val mins = secs / 60L
    return when {
        mins < 60L -> "${max(1L, mins)}m"
        mins < 24 * 60L -> {
            val h = mins / 60L; val m = mins % 60L
            if (m == 0L) "${h}h" else "${h}h ${m}m"
        }
        else -> "${mins / (24 * 60L)}d ${(mins % (24 * 60L)) / 60L}h"
    }
}

/** The parts of a trade, in the order they happen: each one is a place to jump to. */
internal enum class ReviewStep(val label: String) {
    BEFORE("Before"), ENTRY("Entry"), EXIT("Exit"), AFTER("After");

    /** How many candles are shown there: Before stops one short of the entry. */
    fun cursor(t: PositionTool, total: Int): Int = when (this) {
        BEFORE -> t.entryIndex.coerceAtLeast(1)
        ENTRY -> t.entryIndex + 1
        EXIT -> (t.exitIndex ?: t.entryIndex) + 1
        AFTER -> total
    }

    companion object {
        /** The parts this trade has: an open one has no exit, and one that closed on the last candle nothing after it. */
        fun of(t: PositionTool, total: Int): List<ReviewStep> = entries.filter {
            when (it) {
                BEFORE -> t.entryIndex > 0
                ENTRY -> true
                EXIT -> t.exitIndex != null
                AFTER -> t.exitIndex != null && t.exitIndex + 1 < total
            }
        }

        fun at(cursor: Int, t: PositionTool): ReviewStep {
            val last = cursor - 1
            return when {
                last < t.entryIndex -> BEFORE
                t.exitIndex == null || last < t.exitIndex -> ENTRY
                last == t.exitIndex -> EXIT
                else -> AFTER
            }
        }
    }
}

@Composable
private fun ReviewSteps(steps: List<ReviewStep>, now: ReviewStep, onStep: (ReviewStep) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(Radius.control)
    Row(Modifier.fillMaxWidth().padding(horizontal = Space.xs).clip(shape).background(scheme.surfaceContainerLow).selectableGroup()) {
        for (step in steps) Box(
            Modifier.weight(1f).heightIn(min = (40f / DENSITY_SCALE).dp).clip(shape).background(if (step == now) scheme.secondaryContainer else Color.Transparent)
                .selectable(selected = step == now, role = androidx.compose.ui.semantics.Role.Tab) { onStep(step) },
            contentAlignment = Alignment.Center,
        ) {
            Text(step.label, style = MaterialTheme.typography.labelLarge, fontWeight = if (step == now) FontWeight.Bold else FontWeight.Normal,
                textDecoration = if (step == now) androidx.compose.ui.text.style.TextDecoration.Underline else null,
                color = if (step == now) scheme.onSecondaryContainer else scheme.onSurface, maxLines = 1, softWrap = false)
        }
    }
}

/** The scrub bar: drag or tap anywhere; ticks mark the entry and exit candles. */
@Composable
private fun ScrubBar(cursor: Int, total: Int, tool: PositionTool?, onScrub: (Int) -> Unit) {
    val accent = MaterialTheme.colorScheme.primary
    val track = MaterialTheme.colorScheme.outline.copy(alpha = 0.6f)
    val tick = MaterialTheme.colorScheme.onSurface
    val scrub by rememberUpdatedState(onScrub)
    fun at(x: Float, width: Float, inset: Float): Int =
        (((x - inset) / max(1f, width - 2 * inset)).coerceIn(0f, 1f) * (total - 1)).roundToInt() + 1
    Canvas(
        Modifier.fillMaxWidth().height(MinTap)
            .semantics {
                contentDescription = "Replay position"
                progressBarRangeInfo = ProgressBarRangeInfo(cursor.toFloat(), 1f..max(1, total).toFloat(), steps = max(0, total - 2))
                setProgress { v -> scrub(v.roundToInt()); true }
            }
            .pointerInput(total) {
                val inset = 12.dp.toPx()
                detectTapGestures { scrub(at(it.x, size.width.toFloat(), inset)) }
            }
            .pointerInput(total) {
                val inset = 12.dp.toPx()
                detectHorizontalDragGestures { change, _ -> scrub(at(change.position.x, size.width.toFloat(), inset)) }
            },
    ) {
        val inset = 12.dp.toPx()
        val w = size.width - 2 * inset
        val y = size.height / 2
        fun xOf(f: Float) = inset + w * f
        drawLine(track, Offset(inset, y), Offset(inset + w, y), 4.dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round)
        val now = if (total <= 1) 1f else (cursor - 1).toFloat() / (total - 1)
        drawLine(accent, Offset(inset, y), Offset(xOf(now), y), 4.dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round)
        tool?.let { t ->
            drawLine(tick, Offset(xOf(sliderFraction(t.entryIndex, total)), y - 9.dp.toPx()), Offset(xOf(sliderFraction(t.entryIndex, total)), y + 9.dp.toPx()), 2.dp.toPx())
            t.exitIndex?.let { x ->
                val c = if (t.won != false) ProfitGreen else LossRed
                drawLine(c, Offset(xOf(sliderFraction(x, total)), y - 9.dp.toPx()), Offset(xOf(sliderFraction(x, total)), y + 9.dp.toPx()), 2.dp.toPx())
            }
        }
        drawCircle(accent, 8.dp.toPx(), Offset(xOf(now), y))
    }
}

@Composable
private fun ControlsRow(
    replay: Replay, timeframe: String,
    onRestart: () -> Unit, onBack: () -> Unit, onToggle: () -> Unit, onNext: () -> Unit,
    onSpeed: (Int) -> Unit, onTimeframe: (String) -> Unit,
) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onRestart, modifier = Modifier.size(MinTap).semantics { contentDescription = "Back to the start" }) { Icon(Icons.Filled.SkipPrevious, null) }
        IconButton(onClick = onBack, modifier = Modifier.size(MinTap).semantics { contentDescription = "One candle back" }) { Icon(Icons.Filled.KeyboardArrowLeft, null) }
        FilledIconButton(onClick = onToggle, modifier = Modifier.size(MinTap).semantics { contentDescription = if (replay.playing) "Pause" else "Play" }) {
            Icon(if (replay.playing) Icons.Filled.Pause else Icons.Filled.PlayArrow, null)
        }
        IconButton(onClick = onNext, modifier = Modifier.size(MinTap).semantics { contentDescription = "Next candle" }) { Icon(Icons.Filled.KeyboardArrowRight, null) }
        Spacer(Modifier.weight(1f))
        DropChoice("${replay.speed}x", "Speed ${replay.speed} times. Change speed", Replay.SPEEDS.map { "${it}x" to it }, replay.speed, onSpeed)
        DropChoice(timeframe, "Timeframe ${Timeframes.words(timeframe)}. Change timeframe", ReviewWindows.TIMEFRAMES.map { it to it }, timeframe, onTimeframe)
    }
}

/** "M15 ▾" / "2x ▾": the chart toolbar's compact drop-down. */
@Composable
private fun <T> DropChoice(label: String, description: String, options: List<Pair<String, T>>, selected: T, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(
            onClick = { open = true }, contentPadding = PaddingValues(start = 8.dp, end = 0.dp),
            modifier = Modifier.sizeIn(minWidth = MinTap, minHeight = MinTap).semantics { contentDescription = description },
        ) {
            Text(label, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, softWrap = false)
            Icon(Icons.Filled.ArrowDropDown, null, tint = MaterialTheme.colorScheme.primary)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((text, value) in options) DropdownMenuItem(
                text = { Text((if (value == selected) "✓ " else "    ") + text) },
                onClick = { open = false; onPick(value) },
            )
        }
    }
}

private val dash = PathEffect.dashPathEffect(floatArrayOf(10f, 7f))

/** Text that reads on either theme: the trade's own marks are not direction colours. */
private val ink: Color get() = if (Palette.dark) Color(0xFFE6EDF3) else Color(0xFF1F2328)
private val pill: Color get() = if (Palette.dark) Color(0xE6161B22) else Color(0xE6FFFFFF)

private fun DrawScope.label(text: String, x: Float, y: Float, color: Color, paint: Paint) {
    paint.color = color.toArgb()
    drawContext.canvas.nativeCanvas.drawText(text, x, y, paint)
}

/** A word on a small rounded ground, so it reads over candles. [x],[y] are its left and baseline. */
private fun DrawScope.tag(text: String, x: Float, y: Float, color: Color, paint: Paint, ground: Color = pill, alpha: Float = 1f): RectF {
    val w = paint.measureText(text)
    val pad = paint.textSize * 0.35f
    val r = RectF(x - pad, y - paint.textSize * 0.95f, x + w + pad, y + paint.textSize * 0.3f)
    drawRoundRect(ground.copy(alpha = ground.alpha * alpha), Offset(r.left, r.top), Size(r.width(), r.height()), androidx.compose.ui.geometry.CornerRadius(pad, pad))
    label(text, x, y, color.copy(alpha = alpha), paint)
    return r
}

private fun DrawScope.drawAxes(st: ChartState, paint: Paint, digits: Int, timeFmt: SimpleDateFormat, dayFmt: SimpleDateFormat) {
    drawRect(Palette.axisBackground, Offset(st.plotWidth, 0f), Size(st.priceAxisPx, size.height))
    drawRect(Palette.axisBackground, Offset(0f, st.plotHeight), Size(size.width, st.timeAxisPx))
    val wanted = (st.plotHeight / (paint.textSize * 1.8f)).toInt().coerceIn(3, 16)
    for (tick in priceAxisTicks(st.priceMin, st.priceMax, wanted, digits)) {
        val y = st.yOf(tick.value)
        if (y < 0f || y > st.plotHeight) continue
        drawLine(Palette.grid, Offset(0f, y), Offset(st.plotWidth, y), 1f)
        label(tick.text, st.plotWidth + 6f, y + paint.textSize * 0.36f, Palette.axisText, paint)
    }
    val s = st.series
    if (s.size == 0) return
    val slots = max(2, (st.plotWidth / (paint.measureText("00 MMM") * 1.6f)).toInt())
    val step = niceTimeStep(st.barsVisible * s.tfSeconds / slots, s.tfSeconds)
    val from = s.timeOfIndex(st.firstVisible)
    val to = s.timeOfIndex(st.firstVisible + st.barsVisible)
    var lastRight = -Float.MAX_VALUE
    for (tick in timeAxisTicks(from, to, step, slots + 4, s::openAt)) {
        val x = st.xOfTime(tick.time)
        if (x < 0f || x > st.plotWidth) continue
        val text = if (step >= 86_400 || tick.startsDay) dayFmt.format(Date(tick.time * 1000)) else timeFmt.format(Date(tick.time * 1000))
        val w = paint.measureText(text)
        val left = x - w / 2
        if (left < 2f || left + w > st.plotWidth - 2f || left < lastRight + 10f) continue
        drawLine(Palette.grid, Offset(x, 0f), Offset(x, st.plotHeight), 1f)
        label(text, left, size.height - 6f, Palette.axisText, paint)
        lastRight = left + w
    }
}

private fun DrawScope.drawContextSeries(
    st: ChartState,
    values: DoubleArray,
    revealed: Int,
    color: Color,
    strokeWidth: Float,
    dashed: Boolean = false,
) {
    val limit = min(values.size, revealed)
    if (limit < 2) return
    val bw = st.barWidthPx.toFloat()
    val path = Path()
    var started = false
    val startIdx = max(0, st.firstIndex - 1)
    val endIdx = min(limit - 1, st.lastIndex + 1)
    for (i in startIdx..endIdx) {
        val v = values[i]
        if (!v.isFinite()) { started = false; continue }
        val x = st.xOf(i.toDouble()) + bw / 2f
        val y = st.yOf(v)
        if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
    }
    if (started) {
        drawPath(
            path = path,
            color = color.copy(alpha = 0.85f),
            style = Stroke(width = strokeWidth, pathEffect = if (dashed) dash else null),
        )
    }
}

private fun DrawScope.drawReviewCandles(st: ChartState) {
    val s = st.series
    if (s.size == 0) return
    val bw = st.barWidthPx.toFloat()
    val body = max(1f, bw * 0.7f)
    for (i in st.firstIndex..st.lastIndex) {
        val x = st.xOf(i.toDouble()) + bw / 2
        val up = s.closes[i] >= s.opens[i]
        val c = if (up) Palette.up else Palette.down
        drawLine(c, Offset(x, st.yOf(s.highs[i])), Offset(x, st.yOf(s.lows[i])), 1f)
        if (bw >= 3f) {
            val top = minOf(st.yOf(s.opens[i]), st.yOf(s.closes[i]))
            val bottom = maxOf(st.yOf(s.opens[i]), st.yOf(s.closes[i]))
            // A hollow body for a falling candle: shape as well as colour.
            if (up) drawRect(c, Offset(x - body / 2, top), Size(body, max(1f, bottom - top)))
            else drawRect(c, Offset(x - body / 2, top), Size(body, max(1f, bottom - top)), style = Stroke(1.2f))
        }
    }
}

/** The last candle the position tool reaches: the exit, or the newest while it is open. */
private fun PositionTool.lastShown(revealed: Int): Int = min(revealed - 1, exitIndex ?: (revealed - 1))

/** Green from the entry to the target, red from the entry to the stop, stepping where the stop moved. */
private fun DrawScope.drawPositionBlocks(st: ChartState, tool: PositionTool, revealed: Int) {
    val end = tool.blockEnd(revealed)
    val x0 = st.xOf(tool.entryIndex.toDouble())
    val x1 = st.xOf(end.toDouble())
    val yEntry = st.yOf(tool.entry)
    tool.target?.let { t ->
        val y = st.yOf(t)
        drawRect(ProfitGreen.copy(alpha = 0.16f), Offset(x0, min(y, yEntry)), Size(x1 - x0, kotlin.math.abs(y - yEntry)))
        drawLine(ProfitGreen.copy(alpha = 0.9f), Offset(x0, y), Offset(x1, y), 1.5f)
    }
    // The entry under the stop's edge, so a stop moved to breakeven shows on it.
    drawLine(ink.copy(alpha = 0.85f), Offset(x0, yEntry), Offset(x1, yEntry), 1.5f)
    val edge = Path()
    val last = revealed - 1
    tool.stops.forEachIndexed { k, (from, stop) ->
        if (from > last) return@forEachIndexed
        val next = tool.stops.getOrNull(k + 1)?.first?.takeIf { it <= last }
        val a = st.xOf(from.toDouble())
        val b = st.xOf((next ?: end).toDouble())
        val y = st.yOf(stop)
        drawRect(LossRed.copy(alpha = 0.16f), Offset(a, min(y, yEntry)), Size(b - a, kotlin.math.abs(y - yEntry)))
        if (k == 0) edge.moveTo(a, y) else edge.lineTo(a, y)
        edge.lineTo(b, y)
    }
    if (tool.stops.isNotEmpty()) drawPath(edge, LossRed.copy(alpha = 0.95f), style = Stroke(2.2f))
}

/** "TP 85,400 · +2.1R" and "SL 84,780 · −1R", placed with collision detection and strictly clamped inside the plot. */
private fun DrawScope.drawPositionLabels(
    st: ChartState, tool: PositionTool, revealed: Int, paint: Paint, density: Float,
    placed: MutableList<ReplayFraming.Box>,
) {
    val last = tool.lastShown(revealed)
    val anchorX = st.xOf(tool.entryIndex.toDouble()) + 4 * density
    val gap = 4 * density
    val pad = paint.textSize * 0.35f
    val row = paint.textSize + gap
    var pinnedTop = 0
    var pinnedBottom = 0
    fun pinned(text: String, side: Int, colour: Color) {
        val w = paint.measureText("▲ $text")
        val px = anchorX.coerceIn(4 * density, max(4 * density, st.plotWidth - w - 2 * pad - 4 * density))
        if (side > 0) tag("▲ $text", px, row * (1 + pinnedTop++), colour, paint)
        else tag("▼ $text", px, st.plotHeight - gap - row * pinnedBottom++, colour, paint)
    }
    tool.targetLabel?.let { text ->
        val side = ReplayFraming.edge(tool.target!!, st.priceMin, st.priceMax)
        if (side != 0) return@let pinned(text, side, ProfitGreen)
        val y = st.yOf(tool.target)
        val above = y < st.yOf(tool.entry)
        val w = paint.measureText(text)
        val box = ReplayFraming.place(anchorX, y, w, paint.textSize * 0.95f, !above, 3 * density, pad, placed,
            minX = 4 * density, maxX = st.plotWidth - 4 * density, top = 2 * density, bottom = st.plotHeight - 2 * density)
        if (box != null) {
            placed += box
            tag(text, box.left + pad, box.bottom - pad, ProfitGreen, paint)
        }
    }
    tool.stopLabel(last)?.let { text ->
        val stopPrice = tool.stopAt(last)!!
        val side = ReplayFraming.edge(stopPrice, st.priceMin, st.priceMax)
        if (side != 0) return@let pinned(text, side, LossRed)
        val y = st.yOf(stopPrice)
        val below = y >= st.yOf(tool.entry)
        val w = paint.measureText(text)
        val box = ReplayFraming.place(anchorX, y, w, paint.textSize * 0.95f, below, 3 * density, pad, placed,
            minX = 4 * density, maxX = st.plotWidth - 4 * density, top = 2 * density, bottom = st.plotHeight - 2 * density)
        if (box != null) {
            placed += box
            tag(text, box.left + pad, box.bottom - pad, LossRed, paint)
        }
    }
}

/** Crisp price tags inside the right price axis column for Entry, SL, TP, and Exit. */
private fun DrawScope.drawPriceAxisBadges(st: ChartState, tool: PositionTool, revealed: Int, paint: Paint, digits: Int) {
    val last = tool.lastShown(revealed)
    val badges = buildList {
        add(Triple(tool.entry, ink, if (Palette.dark) Color(0xFF30363D) else Color(0xFFD0D7DE)))
        tool.stopAt(last)?.let { add(Triple(it, Color.White, LossRed)) }
        tool.target?.let { add(Triple(it, Color.White, ProfitGreen)) }
        if (tool.exitIndex != null && revealed > tool.exitIndex && tool.exit != null) {
            val bg = if (tool.won != false) ProfitGreen else LossRed
            add(Triple(tool.exit, Color.White, bg))
        }
    }.filter { (p, _, _) -> p in st.priceMin..st.priceMax }
        // A stop at the entry, or an exit at the target, is one price: said once.
        .distinctBy { (p, _, _) -> com.golddesk.mobile.chart.ReviewScene.price(p, digits) }
        .sortedBy { (p, _, _) -> st.yOf(p) }
    val h = paint.textSize + 6f
    var lastBottom = -Float.MAX_VALUE
    for ((price, fg, bg) in badges) {
        val rawY = st.yOf(price)
        val top = max(rawY - h / 2f, lastBottom + 2f).coerceIn(0f, max(0f, st.plotHeight - h))
        val text = com.golddesk.mobile.chart.ReviewScene.price(price, digits)
        drawRoundRect(bg, Offset(st.plotWidth + 2f, top), Size(max(1f, st.priceAxisPx - 4f), h), androidx.compose.ui.geometry.CornerRadius(4f, 4f))
        label(text, st.plotWidth + 6f, top + h - 4f, fg, paint)
        lastBottom = top + h
    }
}

private fun DrawScope.drawTradeMarks(
    st: ChartState, review: TradeReview, tool: PositionTool?, marks: List<com.golddesk.mobile.chart.PlacedMark>,
    paint: Paint, density: Float, placed: MutableList<ReplayFraming.Box>,
) {
    val bw = st.barWidthPx.toFloat()
    fun cx(i: Int) = st.xOf(i.toDouble()) + bw / 2
    val r = 5 * density
    val pad = paint.textSize * 0.35f
    for (m in marks) {
        val x = cx(m.index)
        when (m.mark.kind) {
            MarkKind.SIGNAL -> {
                drawLine(ink.copy(alpha = 0.5f), Offset(x, 0f), Offset(x, st.plotHeight), 1.2f, pathEffect = dash)
                tag("Signal", x + 4f, st.plotHeight - 6f, ink, paint)
            }
            MarkKind.ENTRY -> {
                val y = st.yOf(m.mark.price ?: continue)
                val c = if (review.isBuy) Palette.up else Palette.down
                val path = Path().apply {
                    if (review.isBuy) { moveTo(x, y + 2f); lineTo(x - r, y + 2f + r * 1.6f); lineTo(x + r, y + 2f + r * 1.6f) }
                    else { moveTo(x, y - 2f); lineTo(x - r, y - 2f - r * 1.6f); lineTo(x + r, y - 2f - r * 1.6f) }
                    close()
                }
                drawPath(path, c)
                val text = "Entry"
                val w = paint.measureText(text)
                val box = ReplayFraming.place(x - w / 2f, y, w, paint.textSize * 0.95f, !review.isBuy, r * 2.1f, pad, placed,
                    minX = 4 * density, maxX = st.plotWidth - 4 * density, top = 2 * density, bottom = st.plotHeight - 2 * density)
                if (box != null) {
                    placed += box
                    tag(text, box.left + pad, box.bottom - pad, ink, paint)
                }
            }
            MarkKind.PARTIAL -> {
                val y = st.yOf(m.mark.price ?: continue)
                drawCircle(ink, r * 0.8f, Offset(x, y), style = Stroke(1.6f))
                tag("Part closed", x + r + 2f, y - r, ink, paint)
            }
            MarkKind.EXIT -> {
                val y = st.yOf(m.mark.price ?: continue)
                val c = if (tool?.won != false) ProfitGreen else LossRed
                drawCircle(c, r * 1.1f, Offset(x, y))
                drawLine(Color.White, Offset(x - r * 0.5f, y - r * 0.5f), Offset(x + r * 0.5f, y + r * 0.5f), 1.8f)
                drawLine(Color.White, Offset(x - r * 0.5f, y + r * 0.5f), Offset(x + r * 0.5f, y - r * 0.5f), 1.8f)
                // Concise on-chart badge (full price & cash P/L are already in the header and price axis)
                val text = tool?.exitLabel?.let { full ->
                    val parts = full.split(" · ")
                    if (parts.size >= 2) "Exit · ${parts[1]}" else full
                } ?: "Exit"
                val w = paint.measureText(text)
                val box = ReplayFraming.place(x - w / 2f, y, w, paint.textSize * 0.95f, true, r * 1.8f, pad, placed,
                    minX = 4 * density, maxX = st.plotWidth - 4 * density, top = 2 * density, bottom = st.plotHeight - 2 * density)
                if (box != null) {
                    placed += box
                    tag(text, box.left + pad, box.bottom - pad, Color.White, paint, ground = c.copy(alpha = 0.94f))
                }
            }
        }
    }
}

/**
 * The review's few marks. A new one comes in over [t] (0..1): it fades in,
 * its line slides in from the left and a ring pulses where it ends.
 */
private fun DrawScope.drawFocus(
    st: ChartState, shown: List<ShownFocus>, arrived: List<ReviewFocus>, t: Float, paint: Paint, density: Float,
    placed: MutableList<ReplayFraming.Box>,
) {
    val s = st.series
    if (s.size == 0) return
    val bw = st.barWidthPx.toFloat()
    fun cx(i: Int) = st.xOf(i.toDouble()) + bw / 2
    val right = st.xOf(s.size.toDouble()) + bw
    for (sf in shown) {
        val f = sf.focus
        val fresh = f in arrived
        val k = if (fresh) t.coerceIn(0f, 1f) else 1f
        val alpha = sf.alpha * k
        val c = focusColour(f)
        val y = st.yOf(f.price)
        val slide = (1f - k) * 28 * density
        val x0 = cx(f.index) - slide
        val x1 = when (f.kind) {
            "bos", "choch" -> cx(f.knownAt)
            "sweep" -> cx(f.knownAt)
            else -> f.until?.takeIf { it < s.size }?.let { cx(it) } ?: right
        }
        when (f.kind) {
            "bos", "choch" -> drawLine(c.copy(alpha = alpha), Offset(x0, y), Offset(x1, y), (if (f.kind == "choch") 1.6f else 1.2f) * density,
                pathEffect = if (f.kind == "bos") dash else null)
            "liquidity" -> drawLine(c.copy(alpha = alpha), Offset(x0, y), Offset(x1, y), 1.1f * density, pathEffect = dash)
            "sweep" -> {
                drawLine(c.copy(alpha = alpha * 0.8f), Offset(x0, y), Offset(x1, y), 1.1f * density, pathEffect = dash)
                drawCircle(c.copy(alpha = alpha), 3.5f * density, Offset(x1, y), style = Stroke(1.6f))
            }
            else -> drawLine(c.copy(alpha = alpha * 0.85f), Offset(x0, y), Offset(x1, y), 1f * density)
        }
        if (fresh && k < 1f) {
            // The pulse: a ring that grows and fades where the mark ends.
            val ring = (4 + 18 * k) * density
            drawCircle(c.copy(alpha = (1f - k) * 0.9f), ring, Offset(min(x1, st.plotWidth - ring), y), style = Stroke(2f * density))
        }
        // The word, beside its own line and clear of the others: the other side of the line
        // or a label's width along it, else left out rather than drifting to another level.
        if (y < 0f || y > st.plotHeight) continue
        val w = paint.measureText(f.label)
        val lx = when (f.kind) { "bos", "choch" -> (x0 + x1) / 2 - w / 2; else -> min(x1, st.plotWidth) - w - 8 * density }
        val above = when (f.kind) { "bos", "choch" -> f.bullish; "support" -> false; "resistance" -> true; else -> f.direction == "bearish" }
        val pad = paint.textSize * 0.35f
        val box = ReplayFraming.place(lx, y, w, paint.textSize * 0.95f, above, 3 * density, pad, placed,
            minX = 4 * density, maxX = st.plotWidth - 2 * density, top = 0f, bottom = st.plotHeight) ?: continue
        placed += box
        tag(f.label, box.left + pad, box.bottom - pad, c, paint, alpha = alpha)
    }
}

/** Behind Layers: every swing, order block or break, quietly, under the review's own marks. */
private fun DrawScope.drawLayers(st: ChartState, events: List<MarketStructureEvent>, layers: ReviewLayers, paint: Paint) {
    if (layers == ReviewLayers()) return
    val s = st.series
    if (s.size == 0) return
    val bw = st.barWidthPx.toFloat()
    fun cx(i: Int) = st.xOf(i.toDouble()) + bw / 2
    val right = cx(s.size - 1) + bw
    val muted = Palette.axisText.copy(alpha = 0.7f)
    if (layers.orderBlocks) for (e in events) if (e.kind == "order_block") {
        val c = if (e.bullish) Palette.up else Palette.down
        val left = st.xOf(e.index.toDouble())
        val top = st.yOf(e.price)
        drawRect(c.copy(alpha = 0.08f), Offset(left, top), Size(max(1f, right - left), max(1f, st.yOf(e.bottom) - top)))
    }
    for (e in events) when (e.kind) {
        "bos", "choch" -> if (layers.allBreaks) {
            val c = (if (e.bullish) Palette.up else Palette.down).copy(alpha = 0.5f)
            drawLine(c, Offset(cx(e.index), st.yOf(e.price)), Offset(cx(e.knownAt), st.yOf(e.price)), 1f, pathEffect = dash)
        }
        "swing_high" -> if (layers.swings) { val w = paint.measureText("H"); label("H", cx(e.index) - w / 2, st.yOf(e.price) - 5f, muted, paint) }
        "swing_low" -> if (layers.swings) { val w = paint.measureText("L"); label("L", cx(e.index) - w / 2, st.yOf(e.price) + paint.textSize + 3f, muted, paint) }
    }
}
