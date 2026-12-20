package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.ShowChart
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.golddesk.mobile.data.BrandSymbols
import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.MarketCatalog
import com.golddesk.mobile.data.MarketCategory
import com.golddesk.mobile.data.MyMarkets
import com.golddesk.mobile.data.Prefs
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.Locale
import com.golddesk.mobile.data.DefaultMarkets

/**
 * Competition-grade Quotes / Markets Watchlist (MT5 Quotes + cTrader Markets + TradingView Watchlist):
 * - Category tabs (All, Open, Metals, Forex, Indices, Crypto, Energy)
 * - Auto-adds any pair traded on MT5 (open position or pending order)
 * - Streams live Bid/Ask ticks for every visible pair (`client.watch(...)`)
 * - MT5/cTrader big-figure + bold pip quote cards, spread pill, micro sparkline, and live P&L badges
 * - 1-tap Chart, 1-tap Trade, swipe-to-remove, and multi-select "+ Add pair" MT5 broker catalog sheet.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MarketsScreen(
    session: CoreSession,
    prefs: Prefs,
    contentPadding: PaddingValues,
    onOpenChart: (String) -> Unit,
    onOpenTrade: (String) -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val markets = rememberMarkets(session)
    val state = session.state
    val allBrokerSymbols = remember(state?.specs) { state?.specs?.keys?.sorted().orEmpty() }
    val positions = state?.positions.orEmpty()
    val orders = state?.orders.orEmpty()

    val defaultSymbols = remember(markets, state?.specs) {
        if (markets.restricted) markets.choosable.ifEmpty { listOf(DefaultMarkets.FIRST) }
        else (allBrokerSymbols.takeIf { it.size in 1..12 } ?: buildList {
            addAll(MarketCatalog.starterPack(MarketCategory.FOREX, allBrokerSymbols).take(4).ifEmpty { DefaultMarkets.FX_MAJORS.take(4) })
            addAll(MarketCatalog.starterPack(MarketCategory.INDICES, allBrokerSymbols).take(2).ifEmpty { DefaultMarkets.INDICES.take(2) })
            addAll(MarketCatalog.starterPack(MarketCategory.CRYPTO, allBrokerSymbols).take(1).ifEmpty { listOf("BTCUSD") })
            addAll(MarketCatalog.starterPack(MarketCategory.INDICES, allBrokerSymbols).take(4))
        })
            .plus(BrandSymbols.indices(allBrokerSymbols, emptyList()).values)
            .distinct()
    }
    val marketAccount = MyMarkets.accountKey(state?.login ?: 0L, state?.server.orEmpty())
    var edits by remember(marketAccount) { mutableStateOf(prefs.chartMarketEdits(marketAccount)) }
    fun saveEdits(next: MyMarkets.Edits) {
        edits = next
        prefs.setChartMarketEdits(marketAccount, next)
    }

    // Automatically add any symbol with an open MT5 position or pending order.
    LaunchedEffect(marketAccount, positions, orders, defaultSymbols) {
        if (marketAccount == "none") return@LaunchedEffect
        val updated = MarketCatalog.autoAddTraded(edits, defaultSymbols, positions, orders)
        if (updated != null) saveEdits(updated)
    }

    val watchlist = remember(defaultSymbols, edits, markets) {
        MyMarkets.list(defaultSymbols, edits)
            .filter { !markets.restricted || markets.allows(it) }
            .ifEmpty { listOf(prefs.chartSymbol.ifBlank { DefaultMarkets.FIRST }) }
    }

    // Keep live Bid/Ask quotes streaming for every symbol on the watchlist while this screen is open.
    LaunchedEffect(session, watchlist) {
        while (true) {
            if (watchlist.isNotEmpty()) runCatching { session.client.watch(watchlist) }
            com.golddesk.mobile.engine.visibleDelay(35_000)
        }
    }

    // Rolling in-memory sparkline history + last tick direction per symbol.
    val sparklines = remember(session) { mutableStateMapOf<String, List<Double>>() }
    val lastDirs = remember(session) { mutableStateMapOf<String, Int>() }
    val liveQuotes = session.quotes
    LaunchedEffect(liveQuotes.values.toList()) {
        for ((sym, q) in liveQuotes) {
            if (!q.bid.isFinite() || q.bid <= 0.0) continue
            val prev = sparklines[sym].orEmpty()
            val last = prev.lastOrNull()
            if (last == null || last != q.bid) {
                if (last != null) lastDirs[sym] = if (q.bid > last) 1 else -1
                sparklines[sym] = (prev + q.bid).takeLast(28)
            }
        }
    }

    var searchQuery by remember { mutableStateOf("") }
    var selectedCategory by remember { mutableStateOf(MarketCategory.ALL) }
    var sortMode by remember { mutableStateOf("watchlist") } // "watchlist", "open", "az", "spread"
    var catalogOpen by remember { mutableStateOf(false) }
    var removeCandidate by remember { mutableStateOf<String?>(null) }
    var removeRefused by remember { mutableStateOf<String?>(null) }
    var engineSettings by remember(session) { mutableStateOf<CoreSettings?>(null) }
    LaunchedEffect(session) { runCatching { session.client.settings() }.onSuccess { engineSettings = it } }

    val openPositionSymbols = remember(positions, orders) {
        (positions.map { it.symbol.uppercase(Locale.ROOT) } + orders.map { it.symbol.uppercase(Locale.ROOT) }).toSet()
    }
    var showHeatmap by remember { mutableStateOf(false) }

    val filtered = remember(watchlist, searchQuery, selectedCategory, openPositionSymbols, sortMode, liveQuotes, state?.specs) {
        val base = watchlist.filter { sym ->
            val catOk = when (selectedCategory) {
                MarketCategory.ALL -> true
                MarketCategory.POSITIONS -> sym.uppercase(Locale.ROOT) in openPositionSymbols
                else -> MarketCatalog.categoryOf(sym) == selectedCategory
            }
            if (!catOk) return@filter false
            val q = searchQuery.trim()
            if (q.isEmpty()) true
            else sym.contains(q, ignoreCase = true) ||
                markets.label(sym).contains(q, ignoreCase = true) ||
                MarketCatalog.descriptionOf(sym).contains(q, ignoreCase = true)
        }
        when (sortMode) {
            "open" -> base.sortedByDescending { it.uppercase(Locale.ROOT) in openPositionSymbols }
            "az" -> base.sortedBy { markets.label(it).uppercase(Locale.ROOT) }
            "spread" -> base.sortedBy { sym ->
                val q = liveQuotes[sym] ?: state?.quotes?.get(sym)
                if (q != null) MarketCatalog.spreadPips(q.bid, q.ask, state?.specs?.get(sym)) ?: Double.MAX_VALUE
                else Double.MAX_VALUE
            }
            else -> base
        }
    }

    // If the user typed a symbol that their MT5 broker has, offer 1-tap add right inline.
    val inlineBrokerMatches = remember(searchQuery, allBrokerSymbols, watchlist, markets) {
        val q = searchQuery.trim()
        if (q.length < 2) emptyList()
        else MarketCatalog.searchCatalog(
            all = allBrokerSymbols.filter { !markets.restricted || markets.allows(it) },
            query = q,
            labelOf = markets::label,
            limit = 6,
        ).filter { it !in watchlist }
    }

    fun addPair(sym: String) {
        saveEdits(MyMarkets.add(edits, defaultSymbols, sym))
        scope.launch {
            runCatching { session.client.watch(listOf(sym)) }
        }
        onInfo("Added ${markets.label(sym)} to Quotes")
    }

    fun tryRemovePair(sym: String) {
        val why = MyMarkets.whyKeep(sym, watchlist, positions, orders, engineSettings, markets::label)
        if (why != null) {
            removeRefused = why
        } else {
            removeRefused = null
            removeCandidate = sym
        }
    }

    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        // Header: Title + live badge + "+ Add pair" pill
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Quotes", style = MaterialTheme.typography.headlineSmall)
                    Surface(
                        shape = RoundedCornerShape(999.dp),
                        color = (if (session.connected) ProfitGreen else WarnAmber).copy(alpha = 0.14f),
                        border = BorderStroke(1.dp, (if (session.connected) ProfitGreen else WarnAmber).copy(alpha = 0.4f)),
                    ) {
                        Text(
                            if (session.connected) "● Live · ${watchlist.size}" else "▲ Offline",
                            style = MaterialTheme.typography.labelSmall,
                            color = if (session.connected) ProfitGreen else WarnAmber,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                        )
                    }
                }
                Text(
                    "Tap any pair to chart · MT5 trades auto-join this list",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                FilterChip(
                    selected = showHeatmap,
                    onClick = { showHeatmap = !showHeatmap },
                    label = { Text(if (showHeatmap) "List" else "Heatmap", maxLines = 1) },
                )
                Button(
                    onClick = { catalogOpen = true },
                    shape = RoundedCornerShape(14.dp),
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp),
                    modifier = Modifier.heightIn(min = 40.dp),
                ) {
                    Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(4.dp))
                    Text("Add pair", maxLines = 1)
                }
            }
        }

        // Compact search bar
        OutlinedTextField(
            value = searchQuery,
            onValueChange = { searchQuery = it },
            placeholder = { Text("Search your pairs or MT5 broker symbols…", maxLines = 1, overflow = TextOverflow.Ellipsis) },
            leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null, modifier = Modifier.size(20.dp)) },
            trailingIcon = {
                if (searchQuery.isNotEmpty()) {
                    IconButton(onClick = { searchQuery = "" }) { Icon(Icons.Filled.Close, contentDescription = "Clear search") }
                }
            },
            singleLine = true,
            shape = RoundedCornerShape(14.dp),
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        )

        Spacer(Modifier.height(8.dp))

        // Category filter chips
        val categories = remember(openPositionSymbols) {
            buildList {
                add(MarketCategory.ALL)
                if (openPositionSymbols.isNotEmpty()) add(MarketCategory.POSITIONS)
                add(MarketCategory.METALS)
                add(MarketCategory.FOREX)
                add(MarketCategory.INDICES)
                add(MarketCategory.CRYPTO)
                add(MarketCategory.ENERGY)
            }
        }
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            for (cat in categories) {
                val count = when (cat) {
                    MarketCategory.ALL -> watchlist.size
                    MarketCategory.POSITIONS -> watchlist.count { it.uppercase(Locale.ROOT) in openPositionSymbols }
                    else -> watchlist.count { MarketCatalog.categoryOf(it) == cat }
                }
                FilterChip(
                    selected = selectedCategory == cat,
                    onClick = { selectedCategory = cat },
                    label = {
                        Text(
                            if (count > 0 && cat != MarketCategory.ALL) "${cat.label} · $count" else cat.label,
                            maxLines = 1,
                        )
                    },
                    modifier = Modifier.heightIn(min = 38.dp),
                )
            }
        }

        // Column header strip + compact sort switcher (MT5 / cTrader style)
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val sortLabel = when (sortMode) {
                "open" -> "Sort: Open ↓"
                "az" -> "Sort: A–Z"
                "spread" -> "Sort: Spread ↑"
                else -> "SYMBOL"
            }
            Text(
                sortLabel,
                style = MaterialTheme.typography.labelSmall,
                color = if (sortMode == "watchlist") MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary,
                modifier = Modifier
                    .weight(1.35f)
                    .clickable {
                        sortMode = when (sortMode) {
                            "watchlist" -> "open"
                            "open" -> "spread"
                            "spread" -> "az"
                            else -> "watchlist"
                        }
                    },
            )
            Text("Sell / Bid", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.End, modifier = Modifier.weight(0.9f))
            Spacer(Modifier.width(8.dp))
            Text("Buy / Ask", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.End, modifier = Modifier.weight(0.9f))
        }

        removeRefused?.let { why ->
            Surface(
                color = MaterialTheme.colorScheme.errorContainer,
                shape = RoundedCornerShape(12.dp),
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            ) {
                Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(why, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.weight(1f))
                    IconButton(onClick = { removeRefused = null }, modifier = Modifier.size(28.dp)) {
                        Icon(Icons.Filled.Close, contentDescription = "Dismiss", tint = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.size(16.dp))
                    }
                }
            }
        }

        if (showHeatmap) {
            LazyColumn(
                modifier = Modifier.fillMaxWidth().weight(1f),
                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp),
            ) {
                item(key = "market_heatmap") {
                    val items = filtered.map { sym ->
                        val q = liveQuotes[sym] ?: state?.quotes?.get(sym)
                        val pts = sparklines[sym].orEmpty()
                        val first = pts.firstOrNull() ?: q?.bid ?: 0.0
                        val last = pts.lastOrNull() ?: q?.bid ?: 0.0
                        val pct = if (first > 0.0) ((last - first) / first) * 100.0 else 0.0
                        val sp = if (q != null) MarketCatalog.formatSpread(q.bid, q.ask, state?.specs?.get(sym)) ?: "—" else "—"
                        HeatmapQuoteItem(
                            symbol = markets.label(sym),
                            label = MarketCatalog.descriptionOf(sym),
                            changePct = pct,
                            spreadText = sp,
                        )
                    }
                    MarketHeatmapPanel(
                        items = items,
                        onSelectSymbol = { label ->
                            val raw = filtered.firstOrNull { markets.label(it) == label } ?: label
                            onOpenChart(raw)
                        },
                    )
                }
                item(key = "confluence_matrix") {
                    Spacer(Modifier.height(12.dp))
                    ConfluenceMatrixPanel(
                        session = session,
                        symbols = filtered,
                        onSelectCell = { sym, tf ->
                            prefs.chartTimeframe = tf
                            onOpenChart(sym)
                        },
                    )
                }
            }
            return@Column
        }

        LazyColumn(
            modifier = Modifier.fillMaxWidth().weight(1f),
            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 4.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // Quick inline MT5 broker additions when searching for a pair not yet on watchlist
            if (inlineBrokerMatches.isNotEmpty()) {
                item(key = "inline-broker-header") {
                    Text(
                        "Available on your MT5 broker — tap to add",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
                    )
                }
                itemsIndexed(inlineBrokerMatches.distinct(), key = { idx, sym -> "broker-$sym-$idx" }) { _, sym ->
                    Surface(
                        shape = RoundedCornerShape(14.dp),
                        color = MaterialTheme.colorScheme.primary.copy(alpha = 0.08f),
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.35f)),
                        modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).clickable { addPair(sym) },
                    ) {
                        Row(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(markets.label(sym), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                Text(
                                    MarketCatalog.descriptionOf(sym) + " · " + MarketCatalog.categoryOf(sym).label,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            Text("+ Add", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }

            if (filtered.isEmpty()) {
                item(key = "empty-watchlist") {
                    val starterPack = remember(selectedCategory, allBrokerSymbols, watchlist, markets) {
                        if (searchQuery.isNotBlank() || markets.restricted) emptyList()
                        else MarketCatalog.starterPack(selectedCategory, allBrokerSymbols).filter { it !in watchlist }
                    }
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.25f)),
                        modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                    ) {
                        Column(Modifier.padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(
                                if (searchQuery.isNotBlank()) "No watchlist pair matches \"$searchQuery\"" else "No ${selectedCategory.label.lowercase()} pairs on your watchlist yet",
                                style = MaterialTheme.typography.titleSmall,
                                textAlign = TextAlign.Center,
                            )
                            Text(
                                "Add any pair your MT5 broker supports, or open a trade on MT5 and it will join automatically.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                textAlign = TextAlign.Center,
                            )
                            if (starterPack.isNotEmpty()) {
                                Button(
                                    onClick = {
                                        var next = edits
                                        for (s in starterPack) next = MyMarkets.add(next, defaultSymbols, s)
                                        saveEdits(next)
                                        scope.launch { runCatching { session.client.watch(starterPack) } }
                                        onInfo("Added ${starterPack.size} ${selectedCategory.label} pairs to Quotes")
                                    },
                                ) {
                                    Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text("Add ${selectedCategory.label} pack (${starterPack.size} pairs)")
                                }
                            }
                            OutlinedButton(onClick = { catalogOpen = true }) {
                                Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("Browse MT5 symbols")
                            }
                        }
                    }
                }
            }

            itemsIndexed(filtered.distinct(), key = { idx, sym -> "wl-$sym-$idx" }) { _, sym ->
                val spec = state?.specs?.get(sym)
                val quote = liveQuotes[sym] ?: state?.quotes?.get(sym)
                val symPositions = positions.filter { it.symbol.equals(sym, ignoreCase = true) }
                val symOrders = orders.filter { it.symbol.equals(sym, ignoreCase = true) }
                SwipeRevealRow(
                    actions = listOf(
                        SwipeRevealAction.chart(onClick = { onOpenChart(sym) }),
                        SwipeRevealAction.delete(label = "Remove", onClick = { tryRemovePair(sym) }),
                    ),
                ) {
                    QuotePairCard(
                        symbol = sym,
                        label = markets.label(sym),
                        spec = spec,
                        quote = quote,
                        sparkline = sparklines[sym].orEmpty(),
                        tickDir = lastDirs[sym] ?: 0,
                        positions = symPositions,
                        orders = symOrders,
                        onChart = { onOpenChart(sym) },
                        onTrade = { onOpenTrade(sym) },
                    )
                }
            }

            item(key = "add-more-footer") {
                OutlinedButton(
                    onClick = { catalogOpen = true },
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 12.dp).heightIn(min = MinTap),
                ) {
                    Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Add more MT5 pairs (${allBrokerSymbols.size} available)")
                }
            }
        }
    }

    if (catalogOpen) {
        AddMarketCatalogSheet(
            all = allBrokerSymbols.filter { !markets.restricted || markets.allows(it) },
            watchlist = watchlist,
            specs = state?.specs.orEmpty(),
            labelOf = markets::label,
            onToggle = { sym ->
                if (sym in watchlist) tryRemovePair(sym) else addPair(sym)
            },
            onAddPack = { packSyms ->
                var next = edits
                var count = 0
                for (s in packSyms) {
                    if (s !in watchlist) {
                        next = MyMarkets.add(next, defaultSymbols, s)
                        count++
                    }
                }
                if (count > 0) {
                    saveEdits(next)
                    scope.launch { runCatching { session.client.watch(packSyms) } }
                    onInfo("Added $count pair${if (count == 1) "" else "s"} to Quotes")
                }
            },
            onDismiss = { catalogOpen = false },
        )
    }

    removeCandidate?.let { sym ->
        DestructiveConfirmSheet(
            title = "Remove ${markets.label(sym)}?",
            body = "Removes it from your Quotes watchlist and chart picker. Your MT5 account is untouched and you can add it back anytime.",
            confirm = "Remove pair",
            onConfirm = {
                removeCandidate = null
                saveEdits(MyMarkets.remove(edits, defaultSymbols, sym))
                onInfo("Removed ${markets.label(sym)}")
            },
            onDismiss = { removeCandidate = null },
        )
    }
}

@Composable
private fun QuotePairCard(
    symbol: String,
    label: String,
    spec: CoreSpec?,
    quote: CoreTick?,
    sparkline: List<Double>,
    tickDir: Int,
    positions: List<CorePosition>,
    orders: List<CoreOrder>,
    onChart: () -> Unit,
    onTrade: () -> Unit,
) {
    val digits = spec?.digits ?: 2
    val bid = quote?.bid ?: 0.0
    val ask = quote?.ask ?: 0.0
    val live = bid.isFinite() && bid > 0.0 && ask.isFinite() && ask >= bid
    val spreadText = if (live) MarketCatalog.formatSpread(bid, ask, spec) else null
    val openPnl = positions.sumOf { it.profit }
    val hasExposure = positions.isNotEmpty() || orders.isNotEmpty()
    val scheme = MaterialTheme.colorScheme
    val dirColor = when {
        tickDir > 0 -> ProfitGreen
        tickDir < 0 -> LossRed
        else -> scheme.onSurface
    }

    Surface(
        shape = RoundedCornerShape(16.dp),
        color = scheme.surface,
        border = BorderStroke(
            1.dp,
            if (hasExposure) scheme.primary.copy(alpha = 0.45f) else scheme.outline.copy(alpha = 0.25f),
        ),
        modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).clickable(onClick = onChart),
    ) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 11.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                // Left: Symbol + friendly description + spread & sparkline
                Column(Modifier.weight(1.35f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(
                            label,
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (spreadText != null) {
                            Surface(
                                shape = RoundedCornerShape(6.dp),
                                color = scheme.surfaceVariant.copy(alpha = 0.7f),
                            ) {
                                Text(
                                    spreadText,
                                    style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
                                    color = scheme.onSurfaceVariant,
                                    modifier = Modifier.padding(horizontal = 5.dp, vertical = 1.dp),
                                )
                            }
                        }
                    }
                    Text(
                        MarketCatalog.descriptionOf(symbol),
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (sparkline.size >= 2) {
                        val deltaPct = MarketCatalog.changePct(sparkline.first(), sparkline.last())
                        Row(
                            Modifier.padding(top = 3.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            MicroSparkline(
                                points = sparkline,
                                color = if (sparkline.last() >= sparkline.first()) ProfitGreen else LossRed,
                                modifier = Modifier.width(66.dp).height(16.dp),
                            )
                            if (deltaPct != null) {
                                val up = deltaPct >= 0.0
                                Text(
                                    (if (up) "▲ +" else "▼ −") + String.format(Locale.UK, "%.2f%%", kotlin.math.abs(deltaPct)),
                                    style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
                                    color = if (up) ProfitGreen else LossRed,
                                    maxLines = 1,
                                )
                            }
                        }
                    }
                }

                // Right: MT5 / cTrader dual Bid & Ask cells
                QuotePricePill(
                    price = bid,
                    digits = digits,
                    live = live,
                    tint = LossRed,
                    dirColor = dirColor,
                    modifier = Modifier.weight(0.9f),
                )
                Spacer(Modifier.width(6.dp))
                QuotePricePill(
                    price = ask,
                    digits = digits,
                    live = live,
                    tint = ProfitGreen,
                    dirColor = dirColor,
                    modifier = Modifier.weight(0.9f),
                )
            }

            // Bottom strip: Open positions / pending orders badge + 1-tap Chart & Trade actions
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (positions.isNotEmpty()) {
                    val pnlColor = if (openPnl >= 0) ProfitGreen else LossRed
                    val sign = if (openPnl >= 0) "▲ +" else "▼ −"
                    Surface(
                        shape = RoundedCornerShape(8.dp),
                        color = pnlColor.copy(alpha = 0.12f),
                        border = BorderStroke(1.dp, pnlColor.copy(alpha = 0.35f)),
                    ) {
                        Text(
                            "${positions.size} open · $sign${String.format(Locale.UK, "%.2f", kotlin.math.abs(openPnl))}",
                            style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
                            color = pnlColor,
                            modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp),
                        )
                    }
                } else if (orders.isNotEmpty()) {
                    Surface(
                        shape = RoundedCornerShape(8.dp),
                        color = WarnAmber.copy(alpha = 0.14f),
                    ) {
                        Text(
                            "◆ ${orders.size} pending",
                            style = MaterialTheme.typography.labelSmall,
                            color = WarnAmber,
                            modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp),
                        )
                    }
                } else {
                    Text(
                        MarketCatalog.categoryOf(symbol).label,
                        style = MaterialTheme.typography.labelSmall,
                        color = scheme.onSurfaceVariant.copy(alpha = 0.75f),
                    )
                }

                Spacer(Modifier.weight(1f))

                Surface(
                    shape = RoundedCornerShape(8.dp),
                    color = scheme.surfaceVariant.copy(alpha = 0.55f),
                    modifier = Modifier.clip(RoundedCornerShape(8.dp)).clickable(onClick = onChart),
                ) {
                    Row(Modifier.padding(horizontal = 9.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Icon(Icons.Outlined.ShowChart, contentDescription = null, modifier = Modifier.size(14.dp), tint = scheme.onSurface)
                        Text("Chart", style = MaterialTheme.typography.labelSmall, color = scheme.onSurface)
                    }
                }
                Surface(
                    shape = RoundedCornerShape(8.dp),
                    color = scheme.primary.copy(alpha = 0.14f),
                    border = BorderStroke(1.dp, scheme.primary.copy(alpha = 0.4f)),
                    modifier = Modifier.clip(RoundedCornerShape(8.dp)).clickable(onClick = onTrade),
                ) {
                    Text(
                        "Trade",
                        style = MaterialTheme.typography.labelSmall,
                        color = scheme.primary,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun QuotePricePill(
    price: Double,
    digits: Int,
    live: Boolean,
    tint: Color,
    dirColor: Color,
    modifier: Modifier = Modifier,
) {
    val parts = MarketCatalog.formatPriceParts(price, digits)
    val scheme = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(10.dp),
        color = if (live) tint.copy(alpha = 0.08f) else scheme.surfaceVariant.copy(alpha = 0.35f),
        border = BorderStroke(1.dp, if (live) tint.copy(alpha = 0.28f) else scheme.outline.copy(alpha = 0.18f)),
        modifier = modifier,
    ) {
        Box(Modifier.padding(horizontal = 7.dp, vertical = 8.dp), contentAlignment = Alignment.CenterEnd) {
            if (!live) {
                Text("—", style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
            } else {
                Text(
                    buildAnnotatedString {
                        withStyle(SpanStyle(fontSize = 11.sp, color = dirColor.copy(alpha = 0.78f))) {
                            append(parts.prefix)
                        }
                        withStyle(SpanStyle(fontSize = 16.sp, fontWeight = FontWeight.Bold, color = dirColor)) {
                            append(parts.bigPips)
                        }
                        if (parts.pipette.isNotEmpty()) {
                            withStyle(SpanStyle(fontSize = 10.sp, fontWeight = FontWeight.SemiBold, color = dirColor.copy(alpha = 0.8f))) {
                                append(parts.pipette)
                            }
                        }
                    },
                    style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"),
                    maxLines = 1,
                    softWrap = false,
                )
            }
        }
    }
}

@Composable
private fun MicroSparkline(points: List<Double>, color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        if (points.size < 2) return@Canvas
        val lo = points.min()
        val hi = points.max()
        val span = (hi - lo).takeIf { it > 1e-12 } ?: 1.0
        val path = Path()
        val stepX = size.width / (points.size - 1).coerceAtLeast(1)
        points.forEachIndexed { idx, v ->
            val x = idx * stepX
            val y = size.height - (((v - lo) / span).toFloat() * size.height * 0.85f + size.height * 0.075f)
            if (idx == 0) path.moveTo(x, y) else path.lineTo(x, y)
        }
        drawPath(path, color = color.copy(alpha = 0.85f), style = Stroke(width = 1.6.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
        val lastY = size.height - (((points.last() - lo) / span).toFloat() * size.height * 0.85f + size.height * 0.075f)
        drawCircle(color, radius = 2.2.dp.toPx(), center = Offset(size.width, lastY))
    }
}

/**
 * Full MT5 broker catalog browser with category filters, descriptions, and multi-select
 * "+ Add" / "✓ Added" toggles so users can configure all pairs their MT5 account offers in one pass.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AddMarketCatalogSheet(
    all: Collection<String>,
    watchlist: List<String>,
    specs: Map<String, CoreSpec>,
    labelOf: (String) -> String,
    onToggle: (String) -> Unit,
    onAddPack: (List<String>) -> Unit = {},
    onDismiss: () -> Unit,
) {
    var query by remember { mutableStateOf("") }
    var category by remember { mutableStateOf(MarketCategory.ALL) }
    val results = remember(all, query, category) {
        MarketCatalog.searchCatalog(all, query, category, labelOf, limit = 100)
    }
    // 1-tap quick packs matched against this MT5 broker's actual symbol names.
    val quickPacks = remember(all) {
        fun matchRoots(roots: List<String>): List<String> = roots.mapNotNull { want ->
            all.firstOrNull { MarketCatalog.root(it).equals(want, ignoreCase = true) }
        }.distinct()
        listOf(
            "Major FX" to matchRoots(listOf("EURUSD", "GBPUSD", "USDJPY", "USDCAD", "AUDUSD", "USDCHF")),
            "Metals" to matchRoots(listOf("XAUUSD", "XAGUSD")),
            "US Indices" to matchRoots(listOf("NAS100", "USTEC", "US30", "SPX500", "US500")),
            "Crypto" to matchRoots(listOf("BTCUSD", "ETHUSD", "SOLUSD")),
            "Energy" to matchRoots(listOf("USOIL", "UKOIL", "WTI", "XTIUSD")),
        ).filter { it.second.isNotEmpty() }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 18.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("MT5 Symbol Catalog", style = MaterialTheme.typography.titleLarge)
                    Text(
                        "${all.size} pairs supported by your connected MT5 broker",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                TextButton(onClick = onDismiss) { Text("Done") }
            }

            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("Search symbol, currency or asset (e.g. GBPJPY, Oil, Nasdaq)") },
                leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null, modifier = Modifier.size(20.dp)) },
                trailingIcon = {
                    if (query.isNotEmpty()) IconButton(onClick = { query = "" }) { Icon(Icons.Filled.Close, contentDescription = "Clear") }
                },
                singleLine = true,
                shape = RoundedCornerShape(14.dp),
                modifier = Modifier.fillMaxWidth(),
            )

            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                for (c in listOf(
                    MarketCategory.ALL,
                    MarketCategory.METALS,
                    MarketCategory.FOREX,
                    MarketCategory.INDICES,
                    MarketCategory.CRYPTO,
                    MarketCategory.ENERGY,
                    MarketCategory.OTHER,
                )) {
                    FilterChip(
                        selected = category == c,
                        onClick = { category = c },
                        label = { Text(c.label, maxLines = 1) },
                    )
                }
            }

            if (query.isBlank() && quickPacks.isNotEmpty()) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    for ((packName, packSyms) in quickPacks) {
                        val missing = packSyms.count { it !in watchlist }
                        Surface(
                            shape = RoundedCornerShape(12.dp),
                            color = if (missing == 0) ProfitGreen.copy(alpha = 0.12f) else MaterialTheme.colorScheme.primary.copy(alpha = 0.10f),
                            border = BorderStroke(1.dp, (if (missing == 0) ProfitGreen else MaterialTheme.colorScheme.primary).copy(alpha = 0.35f)),
                            modifier = Modifier
                                .clip(RoundedCornerShape(12.dp))
                                .clickable(enabled = missing > 0) { onAddPack(packSyms) },
                        ) {
                            Text(
                                if (missing == 0) "✓ $packName" else "+ $packName ($missing)",
                                style = MaterialTheme.typography.labelMedium,
                                color = if (missing == 0) ProfitGreen else MaterialTheme.colorScheme.primary,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                            )
                        }
                    }
                }
            }

            if (all.isEmpty()) {
                Hint("Connect your MT5 account to browse every pair your broker offers.")
            } else if (results.isEmpty()) {
                Hint("No broker symbols match \"${query.trim()}\" in ${category.label}.")
            } else {
                LazyColumn(
                    modifier = Modifier.fillMaxWidth().heightIn(max = 420.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    itemsIndexed(results.distinct(), key = { idx, sym -> "cat-$sym-$idx" }) { _, sym ->
                        val added = sym in watchlist
                        val spec = specs[sym]
                        val cat = MarketCatalog.categoryOf(sym)
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(12.dp))
                                .clickable { onToggle(sym) }
                                .padding(horizontal = 8.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Box(
                                Modifier
                                    .size(34.dp)
                                    .clip(CircleShape)
                                    .background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.7f)),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    sym.take(3),
                                    style = MaterialTheme.typography.labelSmall,
                                    fontWeight = FontWeight.Bold,
                                    color = MaterialTheme.colorScheme.primary,
                                )
                            }
                            Column(Modifier.weight(1f)) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Text(labelOf(sym), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                    if (labelOf(sym) != sym) {
                                        Text(sym, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                                Text(
                                    buildList {
                                        add(MarketCatalog.descriptionOf(sym))
                                        add(cat.label)
                                        spec?.digits?.let { add("${it}d") }
                                    }.joinToString(" · "),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Surface(
                                shape = RoundedCornerShape(10.dp),
                                color = if (added) ProfitGreen.copy(alpha = 0.14f) else MaterialTheme.colorScheme.primary.copy(alpha = 0.14f),
                                border = BorderStroke(1.dp, (if (added) ProfitGreen else MaterialTheme.colorScheme.primary).copy(alpha = 0.45f)),
                            ) {
                                Row(
                                    Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                                ) {
                                    Icon(
                                        if (added) Icons.Filled.Check else Icons.Filled.Add,
                                        contentDescription = null,
                                        tint = if (added) ProfitGreen else MaterialTheme.colorScheme.primary,
                                        modifier = Modifier.size(15.dp),
                                    )
                                    Text(
                                        if (added) "Added" else "Add",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = if (added) ProfitGreen else MaterialTheme.colorScheme.primary,
                                        fontWeight = FontWeight.SemiBold,
                                    )
                                }
                            }
                        }
                        HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.12f))
                    }
                }
            }
        }
    }
}
