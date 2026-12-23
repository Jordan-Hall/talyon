package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.layout.Box
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.Locale
import java.util.UUID

internal fun tradeNumber(value: Double, digits: Int = 2): String =
    if (value.isFinite()) String.format(Locale.UK, "%.${digits.coerceIn(0, 8)}f", value) else "—"
internal fun tradePrice(value: Double, digits: Int): String = if (value > 0) tradeNumber(value, digits) else "Not set"

/** Words for the Trades screen that are tested without Compose. */
internal object PositionsWords {
    /**
     * The bulk closes worth offering for [positions], each with how many it
     * closes: everything, then buys and sells, winners and losers, and each
     * market, when that group is real (non-empty and not the same as "all").
     */
    fun closeGroups(positions: List<com.golddesk.mobile.data.CorePosition>): List<Pair<String, List<com.golddesk.mobile.data.CorePosition>>> = buildList {
        if (positions.isEmpty()) return@buildList
        add("Close all (${positions.size})…" to positions)
        fun group(label: String, picked: List<com.golddesk.mobile.data.CorePosition>) {
            if (picked.isNotEmpty() && picked.size < positions.size) add("$label (${picked.size})…" to picked)
        }
        group("Close buys", positions.filter { it.isBuy })
        group("Close sells", positions.filter { !it.isBuy })
        // Always offered when anything is in profit, even when every trade is.
        val inProfit = positions.filter { it.net > 0 }
        if (inProfit.isNotEmpty()) add("Close all in profit (${inProfit.size})…" to inProfit)
        group("Close losers", positions.filter { it.net < 0 })
        val markets = positions.groupBy { it.symbol }
        if (markets.size > 1) for ((symbol, picked) in markets.toSortedMap()) group("Close $symbol", picked)
    }

    /** One broker-valid stop move for an overall (basket-average) breakeven pass. */
    data class OverallBeMove(val trade: ManagedTrade, val price: Double, val useBreakevenAction: Boolean)

    /** Result of planning an overall breakeven move across one or more open positions. */
    data class OverallBePlan(val moves: List<OverallBeMove>, val reason: String)

    /**
     * Plan moving every open position in [positions] to the volume-weighted
     * average entry of its `(symbol, side)` group (or its own entry when alone).
     * Each leg whose stop is already at or past that level is skipped.
     */
    fun overallBreakevenPlan(
        positions: List<ManagedTrade>,
        specs: Map<String, CoreSpec>,
        quotes: Map<String, CoreTick>,
    ): OverallBePlan {
        val open = positions.filter { !it.pending }
        if (open.isEmpty()) return OverallBePlan(emptyList(), "No open positions")
        val moves = mutableListOf<OverallBeMove>()
        var firstReason = ""
        for ((key, group) in open.groupBy { it.symbol to it.buy }) {
            val (symbol, buy) = key
            val spec = specs[symbol]
            val limits = spec?.tradeLimits()
            if (limits == null) {
                if (firstReason.isEmpty()) firstReason = "Broker price constraints are unavailable for $symbol"
                continue
            }
            val quote = quotes[symbol]
            val bid = quote?.bid ?: 0.0
            val ask = quote?.ask ?: 0.0
            val totalLots = group.fold(java.math.BigDecimal.ZERO) { acc, it -> acc.add(java.math.BigDecimal.valueOf(it.volume)) }
            if (totalLots <= java.math.BigDecimal.ZERO) continue
            val weighted = group.fold(java.math.BigDecimal.ZERO) { acc, it ->
                acc.add(java.math.BigDecimal.valueOf(it.entry).multiply(java.math.BigDecimal.valueOf(it.volume)))
            }
            val avgEntry = weighted.divide(totalLots, 8, java.math.RoundingMode.HALF_UP).toDouble()
            val check = com.golddesk.mobile.trading.TradeMath.breakeven(buy, avgEntry, 0.0, bid, ask, limits)
            if (!check.available) {
                if (firstReason.isEmpty()) firstReason = check.explanation
                continue
            }
            val sign = if (buy) 1.0 else -1.0
            val target = check.price
            for (leg in group) {
                if (leg.sl > 0.0 && (target - leg.sl) * sign <= 1e-9) continue
                val ownBe = group.size == 1 && leg.tp <= 0.0
                if (!ownBe && leg.tp <= 0.0) {
                    val single = com.golddesk.mobile.trading.TradeMath.breakeven(buy, leg.entry, leg.sl, bid, ask, limits)
                    if (single.available) moves += OverallBeMove(leg, single.price, useBreakevenAction = true)
                    else if (firstReason.isEmpty()) firstReason = "Position #${leg.ticket} has no TP set and is not individually in profit"
                } else {
                    moves += OverallBeMove(leg, target, useBreakevenAction = ownBe)
                }
            }
        }
        val reason = when {
            moves.isNotEmpty() -> ""
            firstReason.isNotEmpty() -> firstReason
            else -> "All stops are already at or beyond overall breakeven"
        }
        return OverallBePlan(moves, reason)
    }
}

@Composable
fun PositionsScreen(session: CoreSession, contentPadding: PaddingValues, onError: (Throwable) -> Unit,
                    onInfo: (String) -> Unit, setMenu: (List<MenuAction>) -> Unit = {}, onOpenEngine: () -> Unit = {},
                    onOpenHistory: () -> Unit = {}) {
    val scope = rememberCoroutineScope()
    val state = session.state
    val account = state?.let { MobileAccount.from(it) }
    var selected by rememberSaveable(account) { mutableStateOf<String?>(null) }
    var action by rememberSaveable(account) { mutableStateOf("edit") }
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    val groups = remember(session, account) { GroupActions(session, onInfo, onError) }
    var flattening by remember { mutableStateOf(false) }
    val bulkBusy = groups.busy || flattening
    var fastBusy by remember { mutableStateOf(false) }
    var propGuardSheetOpen by remember { mutableStateOf(false) }
    var copierSheetOpen by remember { mutableStateOf(false) }
    OnPageStart(Screen.Positions::class) { part -> if (session.paper != null) onInfo("That is for your MT5 account. Switch to it under Accounts.") else if (part == "guardian") propGuardSheetOpen = true else if (part == "copier") copierSheetOpen = true }
    LaunchedEffect(Unit) { while (isActive) { now = System.currentTimeMillis(); com.golddesk.mobile.engine.visibleDelay(1000) } }
    fun open(trade: ManagedTrade, operation: String) {
        selected = session.client.json.encodeToString(ManagedTrade.serializer(), trade); action = operation
    }
    fun requestOverallBe(targets: List<ManagedTrade>) {
        if (bulkBusy || fastBusy || state == null) return
        groups.breakeven(targets)
    }
    fun requestBulkClose(targets: List<ManagedTrade>) {
        val open = targets.filter { !it.pending }
        if (bulkBusy || open.isEmpty()) return
        groups.close(open)
    }
    fun requestBulkCancel(targets: List<ManagedTrade>) {
        val pending = targets.filter { it.pending }
        if (bulkBusy || pending.isEmpty()) return
        groups.close(pending)
    }
    fun runFast(trade: ManagedTrade, fastAction: String) {
        if (fastBusy || bulkBusy || account == null || state?.engine?.armed != true) return
        val live = state.findTrade(trade.ticket, false) ?: return
        val spec = state.specs[live.symbol]
        val quote = session.quotes[live.symbol]
        val digits = spec?.digits ?: 2
        val net = liveNet(live, spec, quote, now) ?: live.net
        val op = when (fastAction) {
            "fast_breakeven" -> {
                val limits = spec?.tradeLimits() ?: return
                val be = com.golddesk.mobile.trading.TradeMath.breakeven(live.buy, live.entry, live.sl, quote?.bid ?: 0.0, quote?.ask ?: 0.0, limits)
                if (!be.available) { onInfo(be.explanation); return }
                buildJsonObject { put("action", "breakeven"); put("price", be.price) } to
                    "Stop moved to breakeven at ${tradePrice(be.price, digits)}"
            }
            "fast_take_profit" -> {
                if (net <= 0.004) return
                buildJsonObject { put("action", "close") } to
                    "Took profit (${Money.format(net, state.currency, signed = true)}) on ${marketName(live.symbol)}"
            }
            else -> return
        }
        fastBusy = true
        scope.launch {
            try {
                val req = live.request(account, "mobile:${UUID.randomUUID()}", op.first)
                val result = session.client.manageTrade(req)
                if (result.ok) onInfo(op.second) else onError(IllegalStateException(result.error.ifBlank { "That was refused, with no reason given." }))
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { onError(e) }
            finally { fastBusy = false; runCatching { session.refresh() } }
        }
    }
    val positions = state?.positions.orEmpty()
    val orders = state?.orders.orEmpty()
    LaunchedEffect(account, positions, orders, bulkBusy) {
        setMenu(if (bulkBusy) emptyList() else buildList {
            add(MenuAction("Refresh account") { scope.launch { session.refresh() } })
            // Both belong to the MT5 account's engine.
            if (session.paper == null) {
                add(MenuAction("Account Guardian…") { propGuardSheetOpen = true })
                add(MenuAction("Trade copier…") { copierSheetOpen = true })
            }
            if (orders.isNotEmpty()) {
                add(MenuAction("Cancel all pending (${orders.size})…") { requestBulkCancel(orders.map { ManagedTrade.from(it) }) })
            }
            // cTrader's bulk close: by side, by result, by market, each saying how many it closes.
            for ((label, picked) in PositionsWords.closeGroups(positions)) add(MenuAction(label) { groups.close(picked.map { ManagedTrade.from(it) }) })
        })
    }
    // What the desk is doing with each signal trade: its basket (targets,
    // breakeven) and its channel's take-profit plan. Read quietly -- an engine
    // without signals simply shows every trade as your own.
    var signals by remember(session) { mutableStateOf(SignalsState()) }
    // Each strategy's own name, so a strategy's trade says which one it is.
    var strategyNames by remember(session) { mutableStateOf<Map<String, String>>(emptyMap()) }
    val rules = remember(session) { mutableStateMapOf<Long, ChannelRules>() }
    LaunchedEffect(session, positions.size + orders.size) {
        while (isActive) {
            runCatching { session.client.signals() }.onSuccess { signals = it }
            runCatching { session.client.settings().strategies.associate { it.id to it.name } }.onSuccess { strategyNames = it }
            val wanted = signals.baskets.map { it.channelId }.distinct().filter { it !in rules }
            for (id in wanted) runCatching { session.client.channelRules(id) }.onSuccess { r -> if (r != null) rules[id] = r }
            com.golddesk.mobile.engine.visibleDelay(15_000)
        }
    }
    val plans = remember(signals, rules.toMap()) {
        buildMap {
            for (b in signals.baskets) {
                val plan = DeskPlan(b.channel, b.targets, b.riskFree, rules[b.channelId])
                for (t in b.tickets) put(t, plan)
            }
        }
    }
    val writable = session.connected && state?.engine?.armed == true && !bulkBusy && !fastBusy
    androidx.compose.runtime.CompositionLocalProvider(LocalStrategyNames provides strategyNames) {
        PositionsContent(
            state = state, quotes = session.quotes, connected = session.connected, now = now, plans = plans, baskets = signals.baskets,
            writable = writable, contentPadding = contentPadding, markets = rememberMarkets(session),
            onAction = ::open, onFastAction = ::runFast, onOverallBe = ::requestOverallBe, onBulkClose = ::requestBulkClose,
            onBulkCancel = ::requestBulkCancel,
            // The whole merged trade, whatever the list is filtered to.
            onGroup = { t, act -> groups.run(mergedTrades(session.state, t.first().ticket).ifEmpty { t }, act) },
            onMerge = if (session.paper != null) null else ({ groups.picking = it }),
            onSplit = { t -> scope.launch { groups.setMerged(mergedTrades(session.state, t.first().ticket).map { it.ticket }, false) } },
            onOpenEngine = onOpenEngine, onOpenHistory = onOpenHistory,
            topBanner = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (session.paper == null) PropGuardHudCard(session = session, onOpenSettings = { propGuardSheetOpen = true })
                    if (positions.isNotEmpty() || orders.isNotEmpty()) {
                        HoldToFlattenButton(
                            enabled = writable,
                            busy = bulkBusy,
                            onTrigger = {
                                if (bulkBusy) return@HoldToFlattenButton
                                flattening = true
                                scope.launch {
                                    runCatching { session.client.ordersBatch("emergency_flatten_and_disarm") }
                                        .onSuccess { onInfo(session.paper?.let { "Everything on ${it.name} is closed and its waiting orders are cancelled. Your MT5 account was not touched." } ?: "Every trade is closed, waiting orders are cancelled and trading is off.") }
                                        .onFailure { onError(it) }
                                    flattening = false
                                    runCatching { session.refresh() }
                                }
                            },
                        )
                    }
                }
            },
        )
    }
    if (propGuardSheetOpen) {
        PropGuardSettingsSheet(session = session, onDismiss = { propGuardSheetOpen = false }, onInfo = onInfo, onError = onError)
    }
    if (copierSheetOpen) {
        CopierRulesSheet(session = session, onDismiss = { copierSheetOpen = false }, onInfo = onInfo, onError = onError)
    }
    selected?.let { raw ->
        val trade = session.client.json.decodeFromString(ManagedTrade.serializer(), raw)
        if (action == "partials") PartialsSheet(session, trade, state?.specs?.get(trade.symbol), onDismiss = { selected = null }, onInfo = onInfo, onError = onError)
        else if (account != null) TradeActionSheet(session, account, trade, action,
            onDismiss = { selected = null }, onInfo = onInfo)
    }
    GroupDialogs(groups, account)
}

/**
 * The Trades list on plain data, so the same screen renders from a live
 * session or from sample data in the debug gallery.
 */
@Composable
internal fun PositionsContent(
    state: CoreState?,
    quotes: Map<String, CoreTick>,
    connected: Boolean,
    now: Long,
    plans: Map<Long, DeskPlan>,
    writable: Boolean,
    contentPadding: PaddingValues,
    markets: Markets,
    onAction: (ManagedTrade, String) -> Unit,
    onOpenEngine: () -> Unit,
    baskets: List<SignalBasket> = emptyList(),
    onOpenHistory: () -> Unit = {},
    onFastAction: ((ManagedTrade, String) -> Unit)? = null,
    onOverallBe: ((List<ManagedTrade>) -> Unit)? = null,
    onBulkClose: ((List<ManagedTrade>) -> Unit)? = null,
    onBulkCancel: ((List<ManagedTrade>) -> Unit)? = null,
    onGroup: ((List<ManagedTrade>, String) -> Unit)? = null,
    onMerge: ((List<ManagedTrade>) -> Unit)? = null,
    onSplit: ((List<ManagedTrade>) -> Unit)? = null,
    topBanner: (@Composable () -> Unit)? = null,
) {
    var tab by rememberSaveable { mutableStateOf(2) }
    var symbol by rememberSaveable { mutableStateOf("") }
    val positions = state?.positions.orEmpty()
    val orders = state?.orders.orEmpty()
    // The filter offers only this build's markets. The list itself never hides
    // a trade: exposure on any other symbol still shows under "All".
    val symbols = markets.offer((positions.map { it.symbol } + orders.map { it.symbol }).distinct().sorted())
    val locked = when {
        state == null -> "Loading your account…"
        !connected -> "Your account is not answering, so trades cannot be changed. Stops at the broker still hold."
        !state.engine.armed -> "Disarmed: arm the account to move stops or close from here."
        else -> null
    }
    // The trades are the screen. The account sits in one slim strip above
    // them, the filters in one row of chips, and every action is on a card.
    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        Surface(Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surface) {
            Column(Modifier.padding(start = Space.l, end = Space.s, top = Space.xs, bottom = Space.xs)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Open profit and loss", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                        if (state == null) Text("—", style = MaterialTheme.typography.titleLarge)
                        else {
                            val net = positions.sumOf { liveNet(ManagedTrade.from(it), state.specs[it.symbol], quotes[it.symbol], now) ?: it.net }
                            val c = when { net > 0.004 -> ProfitGreen; net < -0.004 -> LossRed; else -> MaterialTheme.colorScheme.onSurface }
                            Text(
                                (if (net > 0.004) Glyph.UP + " " else if (net < -0.004) Glyph.DOWN + " " else "") + signed(net) + " " + state.currency,
                                style = MaterialTheme.typography.titleLarge, color = c, fontWeight = FontWeight.SemiBold, maxLines = 1,
                            )
                        }
                    }
                    // Closed trades are a screen of their own; this is the way to it
                    // for anyone who has taken History off the bar.
                    TextButton(onClick = onOpenHistory, modifier = Modifier.heightIn(min = MinTap)) { Text("History") }
                }
                Text(
                    "Equity ${state?.let { tradeNumber(it.equity) } ?: "—"} · Free margin ${state?.let { tradeNumber(it.marginFree) } ?: "—"}",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                )
                locked?.let {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                        if (state != null && connected && !state.engine.armed) TextButton(onClick = onOpenEngine, modifier = Modifier.heightIn(min = MinTap)) { Text("Open Account") }
                    }
                }
                val visibleOpen = remember(positions, symbol) {
                    positions.map { ManagedTrade.from(it) }.filter { symbol.isEmpty() || it.symbol == symbol }
                }
                val visiblePending = remember(orders, symbol) {
                    orders.map { ManagedTrade.from(it) }.filter { symbol.isEmpty() || it.symbol == symbol }
                }
                if (visibleOpen.isNotEmpty() && (onOverallBe != null || onBulkClose != null)) {
                    val overallBe = state?.let { PositionsWords.overallBreakevenPlan(visibleOpen, it.specs, quotes) }
                    Row(
                        Modifier.fillMaxWidth().padding(top = Space.xs, end = Space.l - Space.s),
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        if (onOverallBe != null) {
                            val canMove = writable && (overallBe?.moves?.isNotEmpty() == true)
                            ActionButton(
                                label = if (visibleOpen.size > 1) "Overall BE (${visibleOpen.size})" else "Breakeven",
                                modifier = Modifier.weight(1f),
                                enabled = canMove,
                                tag = "positions-overall-be",
                            ) { onOverallBe(visibleOpen) }
                        }
                        if (onBulkClose != null) {
                            ActionButton(
                                label = if (visibleOpen.size > 1) "Close all (${visibleOpen.size})" else "Close",
                                modifier = Modifier.weight(1f),
                                enabled = writable,
                                danger = true,
                                tag = "positions-close-all",
                            ) { onBulkClose(visibleOpen) }
                        }
                    }
                }
                if (visiblePending.isNotEmpty() && onBulkCancel != null) {
                    Row(
                        Modifier.fillMaxWidth().padding(top = Space.xs, end = Space.l - Space.s),
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        ActionButton(
                            label = if (visiblePending.size > 1) "Cancel all pending (${visiblePending.size})" else "Cancel pending",
                            modifier = Modifier.fillMaxWidth(),
                            enabled = writable,
                            danger = true,
                            tag = "positions-cancel-pending",
                        ) { onBulkCancel(visiblePending) }
                    }
                }
            }
        }
        // One row of compact chips: what to list, then which market.
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Space.l, vertical = Space.xs),
            horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically,
        ) {
            FilterChip(selected = tab == 2, onClick = { tab = 2 }, label = { Text("All · ${positions.size + orders.size}") }, modifier = Modifier.heightIn(min = MinTap))
            FilterChip(selected = tab == 0, onClick = { tab = 0 }, label = { Text("Positions · ${positions.size}") }, modifier = Modifier.heightIn(min = MinTap))
            FilterChip(selected = tab == 1, onClick = { tab = 1 }, label = { Text("Pending · ${orders.size}") }, modifier = Modifier.heightIn(min = MinTap))
            if (symbols.size > 1 || symbol.isNotEmpty()) {
                VerticalDivider(Modifier.height(24.dp))
                FilterChip(selected = symbol.isEmpty(), onClick = { symbol = "" }, label = { Text("Every market") }, modifier = Modifier.heightIn(min = MinTap))
                symbols.forEach { name -> FilterChip(selected = symbol == name, onClick = { symbol = name }, label = { Text(marketName(markets.label(name))) }, modifier = Modifier.heightIn(min = MinTap)) }
            }
        }
    LazyColumn(Modifier.fillMaxWidth().weight(1f).testTag("trade-workspace"),
        contentPadding = PaddingValues(start = Space.l, end = Space.l, top = Space.xs, bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        if (topBanner != null) {
            item(key = "propguard_and_killswitch") { topBanner() }
        }
        val trades = when (tab) {
            0 -> positions.map { ManagedTrade.from(it) }
            1 -> orders.map { ManagedTrade.from(it) }
            else -> positions.map { ManagedTrade.from(it) } + orders.map { ManagedTrade.from(it) }
        }
        val filtered = trades.filter { symbol.isEmpty() || it.symbol == symbol }
        if (filtered.isEmpty()) item {
            Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surface) {
                Column(Modifier.padding(Space.xl), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(when (tab) { 0 -> "No open positions"; 1 -> "No pending orders"; else -> "Nothing open" }, style = MaterialTheme.typography.titleMedium)
                    Text(
                        if (symbol.isNotEmpty()) "Nothing on ${marketName(markets.label(symbol))}. Tap Every market to see them all."
                        else if (tab == 1) "A pending order shows here until it fills or you cancel it. Place one from the chart."
                        else "A trade shows here the moment the broker fills it, from a signal, the chart or MT5.",
                        style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        if (onMerge != null && canMerge(filtered)) item(key = "merge-trades") {
            ActionButton("Merge trades", Modifier.fillMaxWidth(), enabled = connected, tag = "positions-merge") { onMerge(filtered) }
        }
        val merged = state?.tradeGroups.orEmpty()
        val groups = if (tab == 2) tradeGroups(filtered, baskets, merged)
        else if (merged.isNotEmpty()) tradeGroups(filtered, emptyList(), merged.map { g -> g.filter { t -> filtered.any { it.ticket == t } } })
        else filtered.map { TradeGroup("${it.pending}:${it.ticket}", it.symbol, listOf(it)) }
        items(groups, key = { it.id }) { group ->
            if (group.trades.size == 1) {
                val trade = group.trades.single()
                TradeCard(trade, state?.specs?.get(trade.symbol), quotes[trade.symbol], now, state?.currency.orEmpty(), writable,
                    onAction = { onAction(trade, it) }, symbolLabel = markets.label(trade.symbol), plan = plans[trade.ticket],
                    startExpanded = groups.size == 1, onFastAction = onFastAction?.let { fn -> { act -> fn(trade, act) } })
            } else {
                val first = group.trades.first()
                GroupCard(group.trades, state?.specs?.get(first.symbol), quotes[first.symbol], now, state?.currency.orEmpty(), writable,
                    onAction = onAction, symbolLabel = markets.label(first.symbol),
                    plan = group.trades.firstNotNullOfOrNull { plans[it.ticket] }, groupId = group.id, groupLabel = group.label,
                    onFastAction = onFastAction, onOverallBe = onOverallBe, onBulkClose = onBulkClose, onBulkCancel = onBulkCancel,
                    onGroup = onGroup?.let { fn -> { act -> fn(group.trades, act) } },
                    onSplit = onSplit?.takeIf { group.id.startsWith("merged:") }?.let { fn -> { fn(group.trades) } })
            }
        }
    }
    }
}

@Composable
internal fun TradeMetric(label: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)
    }
}
