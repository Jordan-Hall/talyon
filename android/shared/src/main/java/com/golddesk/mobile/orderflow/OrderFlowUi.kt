package com.golddesk.mobile.orderflow

import com.golddesk.mobile.orderflow.sources.CmeMarket
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.ui.LossRed
import com.golddesk.mobile.ui.Palette
import com.golddesk.mobile.ui.ProfitGreen
import com.golddesk.mobile.ui.WarnAmber
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.Locale
import kotlin.math.max

/** The signed-in hub session's order flow, or null with no hub or nobody signed in. */
@Composable
fun rememberOrderFlowLink(): OrderFlowLink? {
    val context = LocalContext.current
    val changes by HubRuntime.changes.collectAsState()
    val hub = remember(changes) { HubRuntime.session(context) } ?: return null
    val auth by hub.auth.state.collectAsState()
    return if (auth is HubAuthState.SignedIn) hub.orderFlow else null
}

/** True while the screen is started (visible); false once the app goes to the background. */
@Composable
fun rememberScreenStarted(): Boolean {
    val owner = LocalLifecycleOwner.current
    var started by remember { mutableStateOf(owner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) }
    DisposableEffect(owner) {
        val obs = LifecycleEventObserver { _, e ->
            when (e) {
                Lifecycle.Event.ON_START -> started = true
                Lifecycle.Event.ON_STOP -> started = false
                else -> {}
            }
        }
        owner.lifecycle.addObserver(obs)
        onDispose { owner.lifecycle.removeObserver(obs) }
    }
    return started
}

/**
 * Everything the chart screen needs for order flow, in one place: whether it
 * may show (the brand's `orderflow` switch, a Bitcoin chart, a signed-in hub),
 * whether it does (the user's choice, the screen in front), the settings, the
 * painters and a redraw tick of at most about 30 a second.
 */
class OrderFlowChart(
    /** Where frames come from: the hub's stream, or (gold, your own data) the engine on this phone. */
    val link: OrderFlowFeed?,
    val eligible: Boolean,
    val active: Boolean,
    val prefs: OrderFlowPrefs,
    val setPrefs: (OrderFlowPrefs) -> Unit,
    val painter: OrderFlowPainter,
    val delta: DeltaPainter,
    val profilePainter: ProfilePainter,
    val imbalancePainter: ImbalancePainter,
    val tick: State<Int>,
    /** A chart of a [CmeMarket]: futures order flow drawn on the broker's prices. */
    val market: CmeMarket? = null,
    /** Gold only: which source is chosen and what can be chosen. */
    val goldSources: GoldChoices? = null,
    /** Bitcoin only: plays past minutes into a store of its own; while it is active [link] is that store, not the live one. */
    val replay: OrderFlowReplayController? = null,
    val replayState: ReplayState = ReplayState(),
    /** A crypto chart: which coin, for its units and size choices. */
    val coin: CryptoCoin? = null,
) {
    val gold: Boolean get() = market != null
    /** "spot" on a gold chart, "chart" on the others. */
    val priceWord: String get() = if (market?.gold == true) "chart's spot price" else "chart's price"

    /** The offset to add to an order-flow price to land on the chart; 0 until known. */
    fun offset(): Double = link?.align?.offset() ?: 0.0

    /** How the order flow is lined up with this chart, in words. */
    fun alignLabel(offset: Double): String = if (market != null && goldSources?.route != com.golddesk.mobile.orderflow.sources.GoldRoute.BROKER) {
        OrderFlowAlign.marketLabel(market, offset)
    } else {
        OrderFlowAlign.label(offset)
    }
}

@Composable
fun rememberOrderFlowChart(model: ChartModel, brandSwitchOn: Boolean, brandGoldOn: Boolean = false): OrderFlowChart {
    val context = LocalContext.current
    val density = LocalDensity.current.density
    val link = rememberOrderFlowLink()
    val market = remember(model.symbol) { CmeMarket.forChart(model.symbol) }
    val gold = market != null
    val coin = remember(model.symbol) { if (market == null) CryptoCoin.forChart(model.symbol) else null }
    val settings = remember(market, coin) { OrderFlowSettings(context, gold, market?.takeIf { !it.gold }?.root, coin) }
    var prefs by remember(market, coin) { mutableStateOf(settings.load()) }
    val started = rememberScreenStarted()
    val goldChoices = market?.let { rememberGoldChoices(it, link, brandGoldOn) }
    val sym = OrderFlowSymbols.forChart(model.symbol)
    // Gold and CME markets always offer order flow (from the member's own data); crypto needs the hub's say-so.
    val eligible = if (gold) true else link != null && brandSwitchOn && sym != null
    val feed: OrderFlowFeed? = if (gold) goldChoices?.feed else link
    val active = eligible && feed != null && prefs.show && started
    val want = when {
        !active -> null
        gold && goldChoices?.route == com.golddesk.mobile.orderflow.sources.GoldRoute.BRAND ->
            OrderFlowWant(com.golddesk.mobile.orderflow.sources.BrandGold.SYMBOL, listOf(0))
        !gold && sym != null -> OrderFlowWant(sym, prefs.venueList())
        else -> null
    }
    // Subscribed only while this chart shows it; let go when it does not.
    DisposableEffect(link, want) {
        link?.want(want)
        onDispose { link?.want(null) }
    }
    // Your own gold data: the engine on this phone runs only while the chart shows it.
    val runner = goldChoices?.runner
    val runOwn = active && runner != null && goldChoices?.route == com.golddesk.mobile.orderflow.sources.GoldRoute.OWN
    DisposableEffect(runner, runOwn) {
        if (runOwn) runner?.start()
        onDispose { if (runOwn) runner?.halt() }
    }
    // Replay (Bitcoin only): past minutes from the hub, played into a second store.
    val hubClient = remember(link) { HubRuntime.session(context)?.client }
    val venues = prefs.venueList()
    val replay = remember(link, hubClient, sym, venues, gold) {
        if (gold || link == null || hubClient == null || sym == null) null
        else OrderFlowReplayController(link) { from, to, res -> link.history(hubClient, sym, venues, from, to, res) }
    }
    val replayState by (replay?.state ?: IdleReplay).collectAsState()
    DisposableEffect(replay) { onDispose { replay?.stop() } }
    LaunchedEffect(replay, active) { if (!active) replay?.stop() }
    LaunchedEffect(replay, replayState.active) {
        if (replay == null || !replayState.active) return@LaunchedEffect
        while (true) {
            delay(33)
            replay.tick(System.currentTimeMillis())
        }
    }
    val shown: OrderFlowFeed? = if (replay != null && replayState.active) replay else feed
    val tick = remember { mutableIntStateOf(0) }
    LaunchedEffect(shown, active) {
        val store = shown?.store ?: return@LaunchedEffect
        if (!active) return@LaunchedEffect
        var seen = -1L
        while (true) {
            delay(33)
            val now = store.changes
            if (now != seen) { seen = now; tick.intValue++ }
        }
    }
    // Line the exchange (or, for gold, the futures) up with this chart's prices,
    // once a second, while both are live. For gold this is the basis: spot mid
    // − futures mid, averaged, so it follows the basis as it moves.
    LaunchedEffect(feed, active) {
        val l = feed ?: return@LaunchedEffect
        if (!active) return@LaunchedEffect
        while (true) {
            delay(1_000)
            val now = if (model.nowMs > 0) model.nowMs else System.currentTimeMillis()
            val fresh = model.bid > 0 && model.ask >= model.bid && model.quoteMs > 0 && now - model.quoteMs in -5_000L..30_000L
            val info = l.store.info.value
            val flowMid = l.store.mid()
            if (fresh && info.live && !info.disconnected && flowMid != null) l.align.add((model.bid + model.ask) / 2, flowMid)
        }
    }
    val painter = remember(density) { OrderFlowPainter(density) }
    val delta = remember(density) { DeltaPainter(density) }
    val profilePainter = remember(density) { ProfilePainter(density) }
    val imbalancePainter = remember(density) { ImbalancePainter(density) }
    return OrderFlowChart(
        link = shown, eligible = eligible, active = active, prefs = prefs,
        setPrefs = { next -> prefs = next; settings.save(next) },
        painter = painter, delta = delta, profilePainter = profilePainter, imbalancePainter = imbalancePainter, tick = tick,
        market = market, goldSources = goldChoices, replay = replay, replayState = replayState, coin = coin,
    )
}

private val IdleReplay = kotlinx.coroutines.flow.MutableStateFlow(ReplayState())

/** Replay row: pick how far back, play or pause, speed, a slider to seek, and back to live. Bitcoin only. */
@Composable
private fun OrderFlowReplayRow(of: OrderFlowChart) {
    val replay = of.replay ?: return
    val s = of.replayState
    val scope = rememberCoroutineScope()
    Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("Replay", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
        listOf(15, 30, 60).forEach { m ->
            FilterChip(
                selected = s.active && s.rangeMin == m,
                onClick = { if (!s.loading) scope.launch { replay.start(m, System.currentTimeMillis()) } },
                label = { Text(if (s.loading && s.rangeMin == m) "Loading…" else "Last $m min") },
            )
        }
        if (s.active) {
            TextButton(onClick = { replay.togglePlay(System.currentTimeMillis()) }, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
                Text(if (s.playing) "Pause" else "Play", style = MaterialTheme.typography.labelSmall)
            }
            FilterChip(selected = false, onClick = { replay.cycleSpeed(System.currentTimeMillis()) }, label = { Text("${s.speed}x") })
            androidx.compose.material3.Slider(
                value = s.fraction.toFloat(),
                onValueChange = { replay.seek(it.toDouble(), System.currentTimeMillis()) },
                modifier = Modifier.width(160.dp),
            )
            TextButton(onClick = { replay.stop() }, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
                Text("Back to live", style = MaterialTheme.typography.labelSmall)
            }
        }
    }
    s.note?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = WarnAmber) }
}

/**
 * The line under the price on the chart: what the data is, each exchange's
 * state as a shape and words, how it is aligned, and the controls.
 */
@Composable
fun OrderFlowChartBar(of: OrderFlowChart, onSettings: () -> Unit, onFootprint: (() -> Unit)? = null) {
    if (!of.eligible) return
    if (!of.prefs.show) {
        TextButton(onClick = { of.setPrefs(of.prefs.copy(show = true)) }, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
            Text("Order flow: off · Show", style = MaterialTheme.typography.labelSmall)
        }
        return
    }
    val link = of.link
    if (link == null) {
        // Gold with no source set up yet: say so and offer the way in.
        if (of.gold) {
            TextButton(onClick = onSettings, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
                Text("${of.market?.title} order flow needs a data source · Connect your ${of.market?.label} data", style = MaterialTheme.typography.labelSmall)
            }
        }
        return
    }
    val info by link.store.info.collectAsState()
    @Suppress("UNUSED_VARIABLE") val t = of.tick.value
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val goldProblem = of.goldSources?.problem()
    Column {
        Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(info.meta?.source ?: "Order flow", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
            of.goldSources?.let { g ->
                Text("● From: " + g.liveWords(), style = MaterialTheme.typography.labelSmall, color = muted)
            }
            val wanted = of.prefs.venueList()
            info.status?.venues?.filter { it.id in wanted }?.forEach { v ->
                val caution = v.state == "stale"
                Text(
                    OrderFlowWords.venueLabel(info.meta, v.id) + " " + OrderFlowWords.venueState(v.state),
                    style = MaterialTheme.typography.labelSmall,
                    color = if (caution) WarnAmber else muted,
                )
            }
            TextButton(onClick = { of.setPrefs(of.prefs.copy(ladder = !of.prefs.ladder)) }, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
                Text(if (of.prefs.ladder) "Hide ladder" else "Ladder", style = MaterialTheme.typography.labelSmall)
            }
            if (onFootprint != null) {
                TextButton(onClick = onFootprint, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
                    Text("Footprint", style = MaterialTheme.typography.labelSmall)
                }
            }
            TextButton(onClick = onSettings, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)) {
                Text("Order flow settings", style = MaterialTheme.typography.labelSmall)
            }
        }
        val line = when {
            of.replayState.active -> "Replaying past order flow: this is not live."
            goldProblem != null -> "▲ $goldProblem"
            info.refused != null -> OrderFlowWords.refused(info.refused ?: "")
            info.disconnected -> "▲ Reconnecting: what you see is from before the connection dropped."
            info.meta == null -> "Connecting to order flow…"
            !info.live -> if (of.gold) "Waiting for the order book from your data…" else "Loading the last 15 minutes…"
            else -> link.align.offset()?.let { of.alignLabel(it) }
                ?: if (of.gold) "Lining the futures up with your ${of.priceWord}…" else "Lining the exchange up with your chart's price…"
        }
        val warn = goldProblem != null || info.refused != null || info.disconnected
        Text(line, style = MaterialTheme.typography.labelSmall, color = if (warn) WarnAmber else muted)
        if (!of.gold) OrderFlowReplayRow(of)
        if (info.historyStale) {
            Text("▲ Some order flow was missed while this phone was busy. Earlier history may have gaps.", style = MaterialTheme.typography.labelSmall, color = WarnAmber)
        }
    }
}

/** Cumulative delta under the chart, on the chart's time axis. */
@Composable
fun OrderFlowDeltaPane(model: ChartModel, of: OrderFlowChart, modifier: Modifier = Modifier) {
    val link = of.link ?: return
    val store = link.store
    val info by store.info.collectAsState()
    val meta = info.meta
    @Suppress("UNUSED_VARIABLE") val t = of.tick.value
    val latest = store.read { if (barCount > 0) bar(barCount - 1) else null }
    val zero = MaterialTheme.colorScheme.outline.copy(alpha = 0.6f)
    val lineColour = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.8f)
    Column(modifier.background(MaterialTheme.colorScheme.background)) {
        if (meta != null && latest != null) {
            val barDelta = OrderFlowWords.coins(latest.delta, meta.lot, meta.qd)
            val cvd = OrderFlowWords.coins(latest.cvd, meta.lot, meta.qd)
            Text(
                "Delta this minute ${OrderFlowWords.delta(barDelta, meta)} ${OrderFlowWords.unit(meta)} · " +
                    "Cumulative today ${OrderFlowWords.delta(cvd, meta)} ${OrderFlowWords.unit(meta)} (line)",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(start = 8.dp, top = 2.dp),
                maxLines = 1,
            )
        } else {
            Text("Delta: waiting for trades", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(start = 8.dp, top = 2.dp))
        }
        Canvas(Modifier.fillMaxWidth().weight(1f)) {
            @Suppress("UNUSED_VARIABLE") val v = model.version
            @Suppress("UNUSED_VARIABLE") val tt = of.tick.value
            @Suppress("UNUSED_VARIABLE") val cb = Palette.colourBlind
            of.delta.draw(this, model, store, ProfitGreen, LossRed, lineColour, zero)
        }
    }
}

/**
 * The depth ladder: resting size, and what traded, at each price. Tapping a
 * row offers an order there, through the usual order ticket.
 */
@Composable
fun OrderFlowLadder(of: OrderFlowChart, onRow: (Long) -> Unit, modifier: Modifier = Modifier) {
    val link = of.link ?: return
    val dom by link.store.dom.collectAsState()
    val info by link.store.info.collectAsState()
    val meta = info.meta ?: return
    val d = dom
    val digits = OrderFlowWords.priceDigits(d?.tick ?: 100, meta.pd)
    val largeLots = OrderFlowWords.lots(of.prefs.largeLotCoins, meta.lot, meta.qd)
    val state = rememberLazyListState()
    val scope = rememberCoroutineScope()
    // The rows on screen, so the size bars scale to what the reader can see (all rows before the first layout).
    val visible by remember {
        derivedStateOf { state.layoutInfo.visibleItemsInfo.let { v -> if (v.isEmpty()) 0..Int.MAX_VALUE else v.first().index..v.last().index } }
    }
    // The current price row: the first row at or under the best ask.
    fun priceRow(book: OfDom): Int {
        var idx = 0
        while (idx < book.size && book.price[idx] > book.ba && book.ba > 0) idx++
        return idx
    }
    LaunchedEffect(d != null) {
        if (d == null) return@LaunchedEffect
        state.scrollToItem(max(0, priceRow(d) - 8))
    }
    // Scroll so the current price row sits in the middle of the visible rows.
    fun centre(book: OfDom) {
        val half = max(1, state.layoutInfo.visibleItemsInfo.size / 2)
        scope.launch { state.animateScrollToItem(max(0, priceRow(book) - half)) }
    }
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val label = MaterialTheme.typography.labelSmall
    Surface(
        modifier = modifier.width(LADDER_WIDTH),
        shape = RoundedCornerShape(8.dp),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.95f),
        tonalElevation = 3.dp,
    ) {
        Column(Modifier.padding(4.dp)) {
            Text(
                if (of.gold) "Depth ladder · futures prices · tap a row to order on ${if (of.market?.gold == true) "spot" else "your chart"}" else "Depth ladder · exchange prices · tap a row to order",
                style = label, color = muted,
            )
            TextButton(
                onClick = { d?.let { centre(it) } },
                enabled = d != null,
                contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp),
                modifier = Modifier.align(Alignment.End),
            ) {
                Text("Centre", style = label)
            }
            Row {
                Cell("Price", PRICE_W, label, muted)
                Cell("Bid", COL_W, label, muted); Cell("Ask", COL_W, label, muted)
                Cell("Traded", COL_W, label, muted)
                Cell("Buy 1m", COL_W, label, muted); Cell("Sell 1m", COL_W, label, muted)
                Cell("Delta", COL_W, label, muted)
            }
            if (d == null || d.size == 0) {
                Text("Waiting for the book…", style = label, color = muted, modifier = Modifier.padding(6.dp))
                return@Column
            }
            val bars = LadderMath.bars(d.bid, d.ask, visible.first, visible.last)
            LazyColumn(Modifier.heightIn(max = 340.dp), state = state) {
                items(d.size) { i ->
                    val price = d.price[i]
                    val bid = d.bid[i]; val ask = d.ask[i]
                    val large = bid >= largeLots || ask >= largeLots
                    val best = price == d.bb || price == d.ba
                    val coins = { lots: Long -> OrderFlowWords.coins(lots, meta.lot, meta.qd) }
                    val amt = { v: Double -> OrderFlowWords.amount(v, meta) }
                    val traded = d.sessionBuy[i] + d.sessionSell[i]
                    val delta = coins(d.sessionBuy[i] - d.sessionSell[i])
                    val bg = when {
                        large -> MaterialTheme.colorScheme.secondaryContainer.copy(alpha = 0.7f)
                        best -> MaterialTheme.colorScheme.surfaceVariant
                        else -> androidx.compose.ui.graphics.Color.Transparent
                    }
                    Row(Modifier.fillMaxWidth().background(bg).clickable { onRow(price) }.padding(vertical = 2.dp)) {
                        val weight = if (large || best) FontWeight.Bold else FontWeight.Normal
                        Cell((if (large) "◆ " else "") + OrderFlowWords.price(price, meta.pd, digits), PRICE_W, label, MaterialTheme.colorScheme.onSurface, weight)
                        Cell(if (bid > 0) amt(coins(bid)) else "", COL_W, label, ProfitGreen, weight, bars.bid[i], ProfitGreen)
                        Cell(if (ask > 0) amt(coins(ask)) else "", COL_W, label, LossRed, weight, bars.ask[i], LossRed)
                        Cell(if (traded > 0) amt(coins(traded)) else "", COL_W, label, MaterialTheme.colorScheme.onSurface)
                        Cell(if (d.recentBuy[i] > 0) amt(coins(d.recentBuy[i])) else "", COL_W, label, ProfitGreen)
                        Cell(if (d.recentSell[i] > 0) amt(coins(d.recentSell[i])) else "", COL_W, label, LossRed)
                        Cell(if (traded > 0) OrderFlowWords.delta(delta, meta) else "", COL_W, label, if (delta > 0) ProfitGreen else if (delta < 0) LossRed else muted)
                    }
                }
            }
            if (of.prefs.tape) OrderFlowTape(of, Modifier.padding(top = 4.dp))
            Text("◆ at least ${OrderFlowWords.amount(of.prefs.largeLotCoins, meta)} ${OrderFlowWords.unit(meta)} resting. Buy and Sell: the last minute. Traded and Delta: today (UTC).", style = label, color = muted)
        }
    }
}

@Composable
private fun Cell(
    text: String,
    w: androidx.compose.ui.unit.Dp,
    style: androidx.compose.ui.text.TextStyle,
    colour: androidx.compose.ui.graphics.Color,
    weight: FontWeight = FontWeight.Normal,
    bar: Double = 0.0,
    barColour: androidx.compose.ui.graphics.Color = androidx.compose.ui.graphics.Color.Transparent,
) {
    // A translucent bar behind the number, grown in from the right: this row's size as a share of the largest visible.
    Box(Modifier.width(w).drawBehind {
        if (bar > 0.0) {
            val bw = size.width * bar.toFloat()
            drawRect(barColour.copy(alpha = 0.25f), topLeft = Offset(size.width - bw, 0f), size = Size(bw, size.height))
        }
    }) {
        Text(text, style = style, color = colour, fontWeight = weight, maxLines = 1, softWrap = false, textAlign = TextAlign.End, modifier = Modifier.fillMaxWidth().padding(end = 2.dp))
    }
}

private val PRICE_W = 66.dp
private val COL_W = 38.dp
private val LADDER_WIDTH = 66.dp + 38.dp * 6 + 8.dp

/**
 * A ladder row was tapped: say where the order would go on the broker's
 * prices, then hand over to the usual ticket, which has the stop and target
 * (held by the broker), the stale-price guard and the confirmation.
 */
@Composable
fun LadderOrderPanel(
    units: Long,
    of: OrderFlowChart,
    brokerDigits: Int,
    quoteLive: Boolean,
    onOrder: (buy: Boolean, price: Double) -> Unit,
    onCancel: () -> Unit,
) {
    val meta = of.link?.store?.latestMeta()
    val offset = of.link?.align?.offset()
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("Order at this level", style = MaterialTheme.typography.titleMedium)
        if (meta == null) {
            Text("Order flow has not started yet.", style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = onCancel) { Text("Close") }
            return@Column
        }
        // The ladder's own tick decides the digits: $1 rows for Bitcoin, $0.10 for gold futures.
        val ladderTick = of.link?.store?.dom?.value?.tick ?: if (of.gold) 1L else 100L
        val exchange = OrderFlowWords.price(units, meta.pd, OrderFlowWords.priceDigits(ladderTick, meta.pd))
        Text((if (of.gold) "Futures price: " else "Exchange price: ") + exchange, style = MaterialTheme.typography.bodyMedium)
        val broker = offset?.let { OrderFlowAlign.brokerPrice(units, meta.pd, it, brokerDigits) }
        if (broker == null) {
            Text(
                if (of.gold) "Still lining the futures up with your ${of.priceWord}. Try again in a few seconds."
                else "Still lining the exchange up with your chart's price. Try again in a few seconds.",
                style = MaterialTheme.typography.bodyMedium, color = WarnAmber,
            )
        } else {
            Text(
                "On your chart: ${String.format(Locale.UK, "%,.${brokerDigits}f", broker)} (${of.alignLabel(offset ?: 0.0)})",
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        Text(
            "Trading uses your MT5 account. Next is the usual order ticket: choose the size, the stop and the target, " +
                "which your broker holds, then confirm. Below the market price it is a limit order; above it, a stop order.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (!quoteLive) Text("▲ Your chart's price is not live, so ordering is paused.", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
        val ready = broker != null && quoteLive
        val shown = broker?.let { String.format(Locale.UK, "%,.${brokerDigits}f", it) } ?: ""
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = { if (broker != null) onOrder(true, broker) },
                enabled = ready,
                colors = ButtonDefaults.buttonColors(containerColor = ProfitGreen),
                modifier = Modifier.weight(1f),
            ) { Text("▲ Buy at $shown…") }
            Button(
                onClick = { if (broker != null) onOrder(false, broker) },
                enabled = ready,
                colors = ButtonDefaults.buttonColors(containerColor = LossRed),
                modifier = Modifier.weight(1f),
            ) { Text("▼ Sell at $shown…") }
        }
        TextButton(onClick = onCancel) { Text("Cancel") }
    }
}

/** The short name of a mark kind on its settings chip. */
private fun markKindWords(kind: String): String = when (kind) {
    "large_lot" -> "Large trade"
    "sweep" -> "Sweep"
    "stop_run" -> "Stop run"
    "iceberg" -> "Iceberg"
    "absorption" -> "Absorption"
    "pulled" -> "Size pulled"
    "wall" -> "Wall"
    else -> kind.replace('_', ' ')
}

/** Order flow's settings, in plain words. */
@Composable
fun OrderFlowSettingsPanel(of: OrderFlowChart) {
    val p = of.prefs
    val meta = of.link?.store?.info?.collectAsState()?.value?.meta
    val set = of.setPrefs
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("Order flow", style = MaterialTheme.typography.titleMedium)
        Text(
            "Resting orders show as a heatmap behind the candles: brighter means more size waiting at that price. " +
                "Traded volume shows as ▲ buyers (filled) and ▼ sellers (hollow); bigger means more traded. " +
                "Delta is buying minus selling.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        ToggleRow(
            "Show order flow on the chart",
            if (of.gold) "From ${of.market?.exchange} ${of.market?.label} futures, lined up with your ${of.priceWord}" else "From exchange data, lined up with your chart's prices",
            p.show,
        ) { set(p.copy(show = it)) }
        ToggleRow("Depth ladder", "Resting size and traded volume at each price, with orders from a tap", p.ladder) { set(p.copy(ladder = it)) }
        ToggleRow("Show the tape", "The latest trades as a list, under the depth ladder", p.tape) { set(p.copy(tape = it)) }
        ToggleRow("Volume profile on the right", "The session's traded volume by price, with the busiest price (POC) and the value area (VAH, VAL)", p.profile) { set(p.copy(profile = it)) }
        ToggleRow("Imbalance marks on candles", "A tick beside each finished candle where buyers (green, up arrow) or sellers (red, down arrow) piled in at several prices in a row", p.imbalance) { set(p.copy(imbalance = it)) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = p.showLevels,
                onClick = { set(p.copy(showLevels = !p.showLevels)) },
                label = { Text((if (p.showLevels) "✓ " else "") + "Session levels") },
            )
        }
        ToggleRow(
            "Event marks",
            "Letters on the chart: L large trade, S sweep, R stop run, I iceberg, A absorption, P size pulled. ▲ buyers, ▼ sellers",
            p.marks,
        ) { set(p.copy(marks = it)) }

        // One venue (gold futures, a broker's book): nothing to choose.
        if (!of.gold) {
            Text("Exchanges", style = MaterialTheme.typography.labelLarge)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (id in 0..2) {
                    val on = id in p.venues
                    FilterChip(
                        selected = on,
                        // At least one stays on.
                        onClick = { if (!on) set(p.copy(venues = p.venues + id)) else if (p.venues.size > 1) set(p.copy(venues = p.venues - id)) },
                        label = { Text((if (on) "✓ " else "") + OrderFlowWords.venueLabel(meta, id)) },
                    )
                }
            }
        }

        Text("Colour scale", style = MaterialTheme.typography.labelLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = p.autoScale, onClick = { set(p.copy(autoScale = true)) }, label = { Text("Automatic") })
            FilterChip(selected = !p.autoScale, onClick = { set(p.copy(autoScale = false)) }, label = { Text("Fixed") })
        }
        val unit = if (of.gold) "contracts" else of.coin?.unit ?: "BTC"
        if (!p.autoScale) {
            Choices("Faintest from", if (of.gold) OrderFlowPrefs.GOLD_LO_CHOICES else OrderFlowPrefs.scaled(OrderFlowPrefs.LO_CHOICES, of.coin), p.fixedLoCoins, unit) { set(p.copy(fixedLoCoins = it)) }
            Choices("Brightest at", if (of.gold) OrderFlowPrefs.GOLD_HI_CHOICES else OrderFlowPrefs.scaled(OrderFlowPrefs.HI_CHOICES, of.coin), p.fixedHiCoins, unit) { set(p.copy(fixedHiCoins = it)) }
        }
        Text("Marks", style = MaterialTheme.typography.labelLarge)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (kind in MarkFilter.KINDS) {
                val on = kind !in p.hiddenMarks
                FilterChip(
                    selected = on,
                    onClick = { set(p.copy(hiddenMarks = if (on) p.hiddenMarks + kind else p.hiddenMarks - kind)) },
                    label = { Text((if (on) "✓ " else "") + markKindWords(kind)) },
                )
            }
        }
        Text("Show", style = MaterialTheme.typography.labelLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (level in MarkLevel.values()) {
                FilterChip(selected = p.markLevel == level, onClick = { set(p.copy(markLevel = level)) }, label = { Text(level.words) })
            }
        }
        Text("Dots by", style = MaterialTheme.typography.labelLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = p.bubbleMode == BubbleMode.TOTAL, onClick = { set(p.copy(bubbleMode = BubbleMode.TOTAL)) }, label = { Text("Total") })
            FilterChip(selected = p.bubbleMode == BubbleMode.DELTA, onClick = { set(p.copy(bubbleMode = BubbleMode.DELTA)) }, label = { Text("Delta") })
        }
        Choices("Smallest bubble", if (of.gold) OrderFlowPrefs.GOLD_BUBBLE_CHOICES else OrderFlowPrefs.scaled(OrderFlowPrefs.BUBBLE_CHOICES, of.coin), p.bubbleMinCoins, unit) { set(p.copy(bubbleMinCoins = it)) }
        Choices("Large size on the ladder", if (of.gold) OrderFlowPrefs.GOLD_LARGE_CHOICES else OrderFlowPrefs.scaled(OrderFlowPrefs.LARGE_CHOICES, of.coin), p.largeLotCoins, unit) { set(p.copy(largeLotCoins = it)) }
        Choices("Smallest trade on the tape", if (of.gold) OrderFlowPrefs.GOLD_BUBBLE_CHOICES else OrderFlowPrefs.scaled(OrderFlowPrefs.BUBBLE_CHOICES, of.coin), p.tapeMinCoins, unit) { set(p.copy(tapeMinCoins = it)) }
    }
}

@Composable
private fun ToggleRow(title: String, detail: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyMedium)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

@Composable
private fun Choices(title: String, values: List<Double>, current: Double, unit: String, onPick: (Double) -> Unit) {
    Column {
        Text(title, style = MaterialTheme.typography.labelLarge)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (v in values) {
                val text = if (unit == "contracts") String.format(Locale.UK, "%,.0f", v) else OrderFlowWords.size(v)
                FilterChip(selected = v == current, onClick = { onPick(v) }, label = { Text("$text $unit") })
            }
        }
    }
}
