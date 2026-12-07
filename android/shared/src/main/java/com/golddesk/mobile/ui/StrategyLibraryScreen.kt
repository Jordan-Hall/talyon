package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.BrandSymbols
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.LibraryStrategy
import com.golddesk.mobile.data.MarketResult
import com.golddesk.mobile.data.Markets
import com.golddesk.mobile.data.RunMode
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyBuilder
import com.golddesk.mobile.data.withMode
import java.util.Locale

internal enum class LibrarySort(val label: String) {
    BEST_OOS("Best OOS"),
    HIGHEST_R("Highest R"),
    PROFIT_FACTOR("Profit factor"),
    LOWEST_DD("Lowest DD"),
    MOST_TRADES("Most trades"),
}

internal data class LibraryFilter(
    val query: String = "",
    /** null = all | "metals" | "crypto" | "indices" | "forex" */
    val assetClass: String? = null,
    val market: String? = null,
    val timeframe: String? = null,
    /** null = all | "passed" | "holds" | "confirmed" | "positive" | "unverified" | "loses" */
    val status: String? = null,
    val sort: LibrarySort = LibrarySort.BEST_OOS,
) {
    val isActive: Boolean
        get() = query.isNotBlank() || assetClass != null || market != null || timeframe != null || status != null || sort != LibrarySort.BEST_OOS
}

/**
 * Words, filtering, and best-in-class backtest ranking for the ready-made
 * strategy library.
 */
internal object LibraryWords {
    private val TF_ORDER = listOf("M1", "M5", "M15", "M30", "H1", "H4", "D1", "W1")

    /** What a market's walk-forward result means, in three words or fewer. */
    fun verdict(v: String): String = when (v) {
        "proven" -> "Passed OOS"
        "unproven" -> "Unverified"
        "holds" -> "Held both halves"
        "mixed" -> "Held one half"
        "loses" -> "Lost"
        "no_history" -> "No history yet"
        else -> "Too few trades"
    }

    /**
     * Passed out-of-sample walk-forward + deflated-Sharpe after costs: up colour.
     * Held in one or both halves without passing the full OOS gate: warn amber.
     * Lost: down colour. Too few trades: muted axis tone.
     */
    fun verdictColour(v: String): Color = when (v) {
        "proven" -> Palette.up
        "holds", "mixed", "unproven" -> WarnAmber
        "loses" -> Palette.down
        else -> Palette.axisText
    }

    /** The legend's entries, in the order the colours rank. */
    val LEGEND: List<String> = listOf("proven", "unproven", "loses", "few")

    /** 2 passed OOS, 1 held both halves, 0 the rest: how results rank. */
    private fun rank(r: MarketResult): Int = if (r.proven) 2 else if (r.verdict == "holds") 1 else 0

    /** True when any market on any timeframe of [s] passed the full OOS gate. */
    fun proven(s: LibraryStrategy): Boolean = s.byTimeframe.any { it.proven } || s.results.any { it.proven }

    /** True when [s] waits for a follow-up trigger (2-step sequence) or candle/trend/level confirmations. */
    fun isConfirmed(s: LibraryStrategy): Boolean =
        s.strategy.confirmations.orEmpty().isNotEmpty() ||
            (s.strategy.also.orEmpty().isNotEmpty() && s.strategy.combine != "any")

    /** Short badge describing how [s] confirms entries, or null when it enters on the raw trigger alone. */
    fun confirmationBadge(s: LibraryStrategy): String? {
        val twoStep = s.strategy.also.orEmpty().isNotEmpty() && s.strategy.combine != "any"
        val checks = s.strategy.confirmations.orEmpty().size
        return when {
            twoStep && checks > 0 -> "✓ 2-step + $checks ${if (checks == 1) "check" else "checks"}"
            twoStep -> "✓ 2-step confirmed"
            checks > 0 -> "✓ $checks ${if (checks == 1) "check" else "checks"}"
            else -> null
        }
    }

    /** All testable backtest cells for [s], preferring per-timeframe results when present. */
    fun allResults(s: LibraryStrategy): List<MarketResult> =
        if (s.byTimeframe.isNotEmpty()) s.byTimeframe else s.results

    /** Distinct markets present across [list], ordered with core markets first. */
    fun availableMarkets(list: List<LibraryStrategy>): List<String> {
        val found = LinkedHashSet<String>()
        for (s in list) {
            for (r in allResults(s)) if (r.symbol.isNotBlank()) found.add(r.symbol)
            for (m in s.markets) if (m.isNotBlank()) found.add(m)
        }
        return found.sortedBy { sym -> MARKET_ORDER.indexOf(sym).let { if (it < 0) 999 else it } }
    }

    /** Distinct timeframes offered across [list], in canonical order (M5..D1). */
    fun availableTimeframes(list: List<LibraryStrategy>): List<String> {
        val found = LinkedHashSet<String>()
        for (s in list) found.addAll(s.offered)
        return found.sortedBy { tf -> TF_ORDER.indexOf(tf).let { if (it < 0) 999 else it } }
    }

    /** Asset class bucket for a library market symbol. */
    fun assetClassOf(symbol: String): String = when (symbol.uppercase(Locale.ROOT)) {
        "XAUUSD", "XAGUSD" -> "metals"
        "BTCUSD", "ETHUSD" -> "crypto"
        "NAS100", "GER40", "SP500", "US30", "UK100", "JP225" -> "indices"
        else -> "forex"
    }

    /**
     * Results of [s] restricted to the user's active [market], [assetClass] and
     * [timeframe] filter. Falls back cleanly across `byTimeframe` and `results`.
     */
    fun matchingResults(s: LibraryStrategy, market: String? = null, timeframe: String? = null, assetClass: String? = null): List<MarketResult> {
        val pool = if (timeframe != null && s.byTimeframe.isNotEmpty()) s.byTimeframe else allResults(s)
        return pool.filter { r ->
            (market == null || r.symbol.equals(market, ignoreCase = true)) &&
                (assetClass == null || assetClassOf(r.symbol) == assetClass) &&
                (timeframe == null || r.timeframe.equals(timeframe, ignoreCase = true))
        }
    }

    /** Best result for [s] within the active [market]/[assetClass]/[timeframe] slice. */
    fun focusResult(s: LibraryStrategy, market: String? = null, timeframe: String? = null, assetClass: String? = null): MarketResult? {
        val slice = matchingResults(s, market, timeframe, assetClass).filter { it.verdict != "no_history" }
        return slice.maxWithOrNull(compareBy<MarketResult> { rank(it) }.thenBy { it.profitFactor }.thenBy { it.totalR })
    }

    /** Filter and sort [list] against [filter] using the exact pair/asset-class/timeframe backtest slice. */
    fun filterAndSort(list: List<LibraryStrategy>, filter: LibraryFilter): List<LibraryStrategy> {
        val q = filter.query.trim().lowercase(Locale.ROOT)
        val filtered = list.filter { s ->
            if (filter.timeframe != null && filter.timeframe !in s.offered) return@filter false
            if (filter.market != null && !s.forMarket(filter.market)) return@filter false
            if (filter.assetClass != null) {
                val hasAsset = allResults(s).any { assetClassOf(it.symbol) == filter.assetClass } ||
                    s.markets.any { assetClassOf(it) == filter.assetClass }
                if (!hasAsset) return@filter false
            }
            if (q.isNotEmpty()) {
                val marketText = allResults(s).joinToString(" ") { "${it.symbol} ${MARKET_LABEL[it.symbol].orEmpty()} ${shortLabel(it)} ${assetClassOf(it.symbol)}" }
                val badge = confirmationBadge(s).orEmpty()
                val haystack = "${s.name} ${s.family} ${s.line} ${s.origin} ${s.offered.joinToString(" ")} $marketText $badge".lowercase(Locale.ROOT)
                if (!haystack.contains(q)) return@filter false
            }
            val slice = matchingResults(s, filter.market, filter.timeframe, filter.assetClass)
            when (filter.status) {
                "passed" -> slice.any { it.proven }
                "holds" -> slice.any { it.proven || it.verdict == "holds" }
                "confirmed" -> isConfirmed(s)
                "positive" -> slice.any { it.verdict != "no_history" && it.totalR > 0.0 && it.trades >= 10 }
                "unverified" -> slice.isNotEmpty() && slice.none { it.proven }
                "loses" -> slice.any { it.verdict == "loses" }
                else -> true
            }
        }
        return when (filter.sort) {
            LibrarySort.BEST_OOS -> filtered.sortedWith(
                compareByDescending<LibraryStrategy> { s -> matchingResults(s, filter.market, filter.timeframe, filter.assetClass).count { it.proven } }
                    .thenByDescending { s -> matchingResults(s, filter.market, filter.timeframe, filter.assetClass).count { it.verdict == "holds" } }
                    .thenByDescending { s -> focusResult(s, filter.market, filter.timeframe, filter.assetClass)?.profitFactor ?: 0.0 }
                    .thenByDescending { s -> focusResult(s, filter.market, filter.timeframe, filter.assetClass)?.totalR ?: Double.NEGATIVE_INFINITY },
            )
            LibrarySort.HIGHEST_R -> filtered.sortedByDescending { s ->
                matchingResults(s, filter.market, filter.timeframe, filter.assetClass)
                    .filter { it.verdict != "no_history" }
                    .maxOfOrNull { it.totalR } ?: Double.NEGATIVE_INFINITY
            }
            LibrarySort.PROFIT_FACTOR -> filtered.sortedByDescending { s ->
                matchingResults(s, filter.market, filter.timeframe, filter.assetClass)
                    .filter { it.verdict != "no_history" && it.trades > 0 }
                    .maxOfOrNull { it.profitFactor } ?: 0.0
            }
            LibrarySort.LOWEST_DD -> filtered.sortedBy { s ->
                matchingResults(s, filter.market, filter.timeframe, filter.assetClass)
                    .filter { it.verdict != "no_history" && it.trades >= 10 }
                    .minOfOrNull { it.maxDrawdownR } ?: Double.POSITIVE_INFINITY
            }
            LibrarySort.MOST_TRADES -> filtered.sortedByDescending { s ->
                matchingResults(s, filter.market, filter.timeframe, filter.assetClass).maxOfOrNull { it.trades } ?: 0
            }
        }
    }

    /** Its best OOS-passed market, else one that held, else its best result: what the card leads with. */
    fun lead(s: LibraryStrategy): MarketResult? = s.results.maxWithOrNull(compareBy<MarketResult> { rank(it) }.thenBy { it.totalR })

    /** OOS-passed strategies first, then those with a market that held, then by their best result. */
    fun ordered(list: List<LibraryStrategy>): List<LibraryStrategy> = list.sortedWith(
        compareByDescending<LibraryStrategy> { s -> s.results.count { it.proven } }.thenByDescending { s -> s.results.count { it.verdict == "holds" } }
            .thenByDescending { s -> s.results.maxOfOrNull { it.totalR } ?: 0.0 })

    /** The broker's name for library market [symbol] (XAUUSD, NAS100…), or null when this broker does not list it. */
    fun brokerSymbol(symbol: String, broker: Collection<String>): String? =
        if (broker.isEmpty()) symbol else BrandSymbols.resolve(symbol, broker)

    /** The timeframes [s] runs on, in a few words: "H1", "H4 and D1", "M15 to D1". */
    fun timeframesLine(s: LibraryStrategy): String = s.offered.let {
        when (it.size) { 1 -> it[0]; 2 -> "${it[0]} and ${it[1]}"; else -> "${it.first()} to ${it.last()}" }
    }

    /** The timeframe a strategy's page opens on: its lead result's, else its own. */
    fun leadTimeframe(s: LibraryStrategy): String = lead(s)?.timeframe?.takeIf { it in s.offered } ?: s.timeframe

    /**
     * Library strategy [s] on timeframe [tf], ready to save on [brokerSymbol]:
     * the engine's version for that timeframe, a new id, off and on Alert,
     * every day for crypto and weekdays otherwise.
     */
    fun strategyFor(s: LibraryStrategy, brokerSymbol: String, id: String = StrategyBuilder.newId(), tf: String = s.timeframe): Strategy {
        val base = s.variants[tf] ?: s.strategy
        val days = if (StrategyBuilder.tradesWeekends(brokerSymbol)) List(7) { true } else listOf(true, true, true, true, true, false, false)
        return base.copy(id = id, name = s.name.take(60), symbols = listOf(brokerSymbol), enabled = false, alert = true,
            session = base.session.copy(days = days))
    }

    /**
     * The market a card's "Try on Alert" uses: the card's lead market when this
     * broker lists it and the app offers it, else the best other one that did
     * not lose. Null when none is offered: the card then opens the strategy.
     */
    fun trialMarket(s: LibraryStrategy, broker: Collection<String>, allows: (String) -> Boolean): Pair<MarketResult, String>? {
        val ranked = (listOfNotNull(lead(s)) + s.results.sortedWith(
            compareByDescending<MarketResult> { rank(it) }.thenByDescending { it.totalR })).distinct()
        for (r in ranked) {
            if (r.verdict == "loses") continue
            val sym = brokerSymbol(r.symbol, broker) ?: continue
            if (allows(sym)) return r to sym
        }
        return null
    }

    /**
     * Ready-made strategy [s] on [brokerSymbol], started the only way a
     * ready-made one may start: on Alert (it tells you, you place it). Never Auto.
     */
    fun trial(s: LibraryStrategy, brokerSymbol: String, id: String = StrategyBuilder.newId(), tf: String = s.timeframe): Strategy =
        strategyFor(s, brokerSymbol, id, tf).withMode(RunMode.ALERT)

    /**
     * [settings] with ready-made strategy [st] saved on Alert and its market
     * watched. Whatever mode [st] arrives in, it is saved on Alert: a
     * ready-made strategy never starts on Auto. Auto is turned on later, from
     * the strategy's own page, through the real-money sheet.
     */
    fun startOnAlert(settings: CoreSettings, st: Strategy): CoreSettings = StrategyBuilder.upsert(settings, st.withMode(RunMode.ALERT))

    /** Under a result that did not pass the full out-of-sample walk-forward gate. */
    const val NOT_PROVEN = "Unverified edge: it did not pass out-of-sample walk-forward testing after costs and multiple-testing adjustment. Use on Alert, or test it on your own pair and timeframe first."

    /** "+58R", "−4.9R", "0R": whole R from ten up, one decimal below it. */
    fun shortR(v: Double): String = when {
        !v.isFinite() -> "—"
        kotlin.math.abs(v) >= 9.95 -> signed(v, 0) + "R"
        kotlin.math.abs(v) < 0.05 -> "0R"
        else -> signed(v, 1) + "R"
    }

    /** What a result's R is after, in plain words: "After the spread and swap. No commission." */
    fun costsLine(r: MarketResult): String = when (r.costs) {
        "spread, swap and commission" -> "After the spread, swap and commission."
        "spread and swap" -> "After the spread and swap. No commission."
        "spread" -> "After the spread. No swap or commission."
        else -> "After the spread."
    }

    fun period(r: MarketResult): String {
        val f = java.text.SimpleDateFormat("MMM yyyy", Locale.UK)
        return "${f.format(java.util.Date(r.from * 1000))} to ${f.format(java.util.Date(r.to * 1000))}"
    }
}

/** The ready-made strategies with search, pair, timeframe, OOS status, and sort controls. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LibraryList(list: List<LibraryStrategy>, contentPadding: PaddingValues, onBack: () -> Unit, onTry: (LibraryStrategy) -> Unit = {}, onOpen: (String) -> Unit) {
    var filter by remember { mutableStateOf(LibraryFilter()) }
    val markets = remember(list) { LibraryWords.availableMarkets(list) }
    val timeframes = remember(list) { LibraryWords.availableTimeframes(list) }
    val shown = remember(list, filter) { LibraryWords.filterAndSort(list, filter) }

    Column(
        Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        TextButton(onClick = onBack) { Text("‹ Strategy lab") }
        Text("Ready-made strategies", style = MaterialTheme.typography.headlineMedium)
        WhyLink("Tested out-of-sample across gold, bitcoin, indices and FX after spread and swap. Filter by pair, timeframe, or walk-forward status.", "Ready-made strategies")
        Hint("Educational & testing software only — not financial advice. Settings shown are best-fit historical examples, not guarantees. Nothing beats manual trading; automated tools, backtests, and strategies can fail or have bugs and you remain solely responsible for every trade.")

        // Search bar
        OutlinedTextField(
            value = filter.query,
            onValueChange = { filter = filter.copy(query = it) },
            placeholder = { Text("Search strategies, setups, or pairs…") },
            singleLine = true,
            trailingIcon = if (filter.query.isNotEmpty()) {
                { TextButton(onClick = { filter = filter.copy(query = "") }) { Text("Clear") } }
            } else null,
            modifier = Modifier.fillMaxWidth().testTag("library-search"),
        )

        // Asset class filter strip (Metals / Indices / Forex / Crypto)
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val classes = listOf(
                null to "All assets",
                "metals" to "Metals",
                "indices" to "Indices",
                "forex" to "Forex",
                "crypto" to "Crypto",
            )
            for ((key, lbl) in classes) {
                FilterChip(
                    selected = filter.assetClass == key,
                    onClick = {
                        val nextClass = if (filter.assetClass == key) null else key
                        val keepMarket = filter.market?.takeIf { nextClass == null || LibraryWords.assetClassOf(it) == nextClass }
                        filter = filter.copy(assetClass = nextClass, market = keepMarket)
                    },
                    label = { Text(lbl) },
                    modifier = Modifier.testTag("library-filter-asset-${key ?: "all"}"),
                )
            }
        }

        // Market / pair filter strip (narrows automatically when an asset class is chosen)
        val visibleMarkets = remember(markets, filter.assetClass) {
            if (filter.assetClass == null) markets else markets.filter { LibraryWords.assetClassOf(it) == filter.assetClass }
        }
        if (visibleMarkets.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(
                    selected = filter.market == null,
                    onClick = { filter = filter.copy(market = null) },
                    label = { Text("All pairs") },
                )
                for (m in visibleMarkets) {
                    FilterChip(
                        selected = filter.market == m,
                        onClick = { filter = filter.copy(market = if (filter.market == m) null else m) },
                        label = { Text(shortLabelSymbol(m)) },
                        modifier = Modifier.testTag("library-filter-market-$m"),
                    )
                }
            }
        }

        // Timeframe filter strip
        if (timeframes.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(
                    selected = filter.timeframe == null,
                    onClick = { filter = filter.copy(timeframe = null) },
                    label = { Text("All TFs") },
                )
                for (tf in timeframes) {
                    FilterChip(
                        selected = filter.timeframe == tf,
                        onClick = { filter = filter.copy(timeframe = if (filter.timeframe == tf) null else tf) },
                        label = { Text(tf) },
                        modifier = Modifier.testTag("library-filter-tf-$tf"),
                    )
                }
            }
        }

        // Interactive OOS status filter + Sort strip
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val statuses = listOf(
                null to "All results",
                "passed" to "● Passed OOS",
                "holds" to "● Held halves",
                "confirmed" to "✓ Confirmed",
                "positive" to "▲ Positive R",
                "unverified" to "▲ Unverified",
                "loses" to "▼ Lost",
            )
            for ((key, lbl) in statuses) {
                FilterChip(
                    selected = filter.status == key,
                    onClick = { filter = filter.copy(status = if (filter.status == key) null else key) },
                    label = { Text(lbl) },
                    modifier = Modifier.testTag("library-filter-status-${key ?: "all"}"),
                )
            }
        }

        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Sort:", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            for (s in LibrarySort.entries) {
                FilterChip(
                    selected = filter.sort == s,
                    onClick = { filter = filter.copy(sort = s) },
                    label = { Text(s.label) },
                )
            }
        }

        // Count + legend + reset
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                "${shown.size} of ${list.size} strategies",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            if (filter.isActive) {
                TextButton(onClick = { filter = LibraryFilter() }) { Text("Reset filters") }
            }
        }
        LibraryLegend()

        if (shown.isEmpty()) {
            WorkspaceCard {
                Text("No matching strategies", style = MaterialTheme.typography.titleSmall)
                Hint("Try broadening your pair, timeframe, or out-of-sample status filter.")
                OutlinedButton(onClick = { filter = LibraryFilter() }, modifier = Modifier.fillMaxWidth()) { Text("Show all strategies") }
            }
        } else {
            for (s in shown) {
                val focus = if (filter.market != null || filter.timeframe != null || filter.assetClass != null) {
                    LibraryWords.focusResult(s, filter.market, filter.timeframe, filter.assetClass)
                } else null
                LibraryCard(s, focus = focus, onTry = { onTry(s) }) { onOpen(s.id) }
            }
        }
    }
}

/** What the colours of the results mean, drawn in those colours. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LibraryLegend() {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        for (v in LibraryWords.LEGEND) {
            Text("● ${LibraryWords.verdict(v)}", style = MaterialTheme.typography.bodySmall, color = LibraryWords.verdictColour(v))
        }
    }
}

/**
 * One ready-made strategy: tap the card to read it, or its one button to try
 * it on Alert. When [focus] is non-null (a pair/TF filter is active), highlights
 * that exact backtest slice's profit factor, drawdown, win rate, and OOS verdict.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LibraryCard(s: LibraryStrategy, focus: MarketResult? = null, onTry: (() -> Unit)? = null, onOpen: () -> Unit) {
    WorkspaceCard {
        Column(Modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("library-${s.id}"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                pictureOf(s)?.let { TemplatePicture(it) }
                Column(Modifier.weight(1f)) {
                    Text(s.name, style = MaterialTheme.typography.titleSmall)
                    Text("${s.family} · ${LibraryWords.timeframesLine(s)}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (focus != null) {
                    Text(
                        LibraryWords.shortR(focus.totalR),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = LibraryWords.verdictColour(focus.shown),
                    )
                }
            }
            val passedOos = focus?.proven ?: LibraryWords.proven(s)
            val confirmBadge = LibraryWords.confirmationBadge(s)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (passedOos) {
                    Surface(shape = RoundedCornerShape(Radius.chip), color = Color.Transparent, border = BorderStroke(1.dp, Palette.up)) {
                        Text("✓ Passed OOS", style = MaterialTheme.typography.labelSmall, color = Palette.up, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
                    }
                } else {
                    NoEdgeBadge()
                }
                if (confirmBadge != null) {
                    Surface(
                        shape = RoundedCornerShape(Radius.chip),
                        color = MaterialTheme.colorScheme.primary.copy(alpha = 0.12f),
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)),
                    ) {
                        Text(
                            confirmBadge,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
            }
            val lead = focus ?: LibraryWords.lead(s)
            val span = lead?.takeIf { it.from > 0 && it.to > 0 }?.let { "Tested ${LibraryWords.period(it)}" }
            Text(s.line, style = MaterialTheme.typography.bodySmall)
            if (span != null) {
                Text(span, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (focus != null && focus.verdict != "no_history") {
                val wr = if (focus.trades > 0) "${(100.0 * focus.wins / focus.trades).toInt()}% win" else "0 trades"
                Surface(
                    color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f),
                    shape = RoundedCornerShape(10.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(Modifier.padding(horizontal = 10.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            "${MARKET_LABEL[focus.symbol] ?: focus.symbol} · ${focus.timeframe} · ${LibraryWords.verdict(focus.shown)}",
                            style = MaterialTheme.typography.labelMedium,
                            color = LibraryWords.verdictColour(focus.shown),
                        )
                        Text(
                            "${focus.trades} trades · $wr · PF ${"%.2f".format(Locale.UK, focus.profitFactor)} · DD ${StrategyLabWords.r(-focus.maxDrawdownR)}",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            } else {
                ResultsStrip(s.results)
            }
            FilledTonalButton(
                onClick = onTry ?: onOpen,
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("library-try-${s.id}"),
            ) { Text("Choose market & add") }
        }
    }
}

/**
 * One even column per market: its name small above its result, the result in
 * the colour of its verdict. Columns share the width, so five markets always
 * fit a phone and never break a number across lines.
 */
@Composable
internal fun ResultsStrip(results: List<MarketResult>) {
    val scheme = MaterialTheme.colorScheme
    Surface(color = scheme.surfaceVariant.copy(alpha = 0.45f), shape = RoundedCornerShape(10.dp),
        modifier = Modifier.fillMaxWidth()) {
        Row(Modifier.padding(vertical = 8.dp, horizontal = 4.dp)) {
            for (r in results.sortedBy { MARKET_ORDER.indexOf(it.symbol).let { i -> if (i < 0) 99 else i } }.take(5)) {
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(shortLabel(r), style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, maxLines = 1, softWrap = false)
                    Text(LibraryWords.shortR(r.totalR), style = MaterialTheme.typography.labelLarge, color = LibraryWords.verdictColour(r.shown),
                        maxLines = 1, softWrap = false)
                }
            }
        }
    }
}

/** The running total of R as a line, over a dashed zero, in the colour of where it ended. */
@Composable
internal fun ResultCurve(curve: List<Double>, modifier: Modifier = Modifier) {
    if (curve.size < 3) return
    val tone = if (curve.last() >= 0) ProfitGreen else LossRed
    val zero = MaterialTheme.colorScheme.outline
    androidx.compose.foundation.Canvas(modifier) {
        val lo = minOf(0.0, curve.min()); val hi = maxOf(0.0, curve.max()); val span = (hi - lo).takeIf { it > 0 } ?: 1.0
        fun y(v: Double) = size.height - ((v - lo) / span).toFloat() * size.height
        drawLine(zero, androidx.compose.ui.geometry.Offset(0f, y(0.0)), androidx.compose.ui.geometry.Offset(size.width, y(0.0)), 1.dp.toPx(),
            pathEffect = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx())))
        val path = androidx.compose.ui.graphics.Path()
        curve.forEachIndexed { i, v -> val x = i * size.width / (curve.size - 1); if (i == 0) path.moveTo(x, y(v)) else path.lineTo(x, y(v)) }
        drawPath(path, tone, style = androidx.compose.ui.graphics.drawscope.Stroke(2.dp.toPx()))
    }
}

/** Wins against losses as one bar, with the counts in words beside it. */
@Composable
internal fun WinLossBar(wins: Int, losses: Int) {
    val total = wins + losses
    if (total <= 0) return
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.weight(1f).height(8.dp).clip(RoundedCornerShape(4.dp))) {
            if (wins > 0) Box(Modifier.weight(wins.toFloat()).fillMaxHeight().background(ProfitGreen))
            if (losses > 0) Box(Modifier.weight(losses.toFloat()).fillMaxHeight().background(LossRed))
        }
        Text("$wins won · $losses lost", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

private val MARKET_ORDER = listOf("XAUUSD", "BTCUSD", "NAS100", "GER40", "SP500", "EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF")
private val MARKET_LABEL = mapOf(
    "XAUUSD" to "Gold", "BTCUSD" to "Bitcoin", "NAS100" to "Nasdaq 100", "GER40" to "DAX 40", "SP500" to "S&P 500",
    "EURUSD" to "EUR/USD", "GBPUSD" to "GBP/USD", "USDJPY" to "USD/JPY", "AUDUSD" to "AUD/USD", "USDCAD" to "USD/CAD", "USDCHF" to "USD/CHF",
)
private fun shortLabelSymbol(sym: String) = when (sym) {
    "XAUUSD" -> "Gold"; "BTCUSD" -> "BTC"; "NAS100" -> "NAS"; "GER40" -> "DAX"; "SP500" -> "S&P"; else -> sym
}
private fun shortLabel(r: MarketResult) = shortLabelSymbol(r.symbol)

/** The builder picture that fits the strategy's entry. */
private fun pictureOf(s: LibraryStrategy): StrategyBuilder.Picture? = StrategyBuilder.fromStrategy(s.strategy)?.let { StrategyBuilder.template(it.template)?.picture }

/**
 * One ready-made strategy: what it does in three lines, where the idea comes
 * from, and what it did on each market we trade, with Use and Change it first
 * on each market this broker lists.
 */
@Composable
internal fun LibraryDetail(
    s: LibraryStrategy,
    markets: Markets,
    broker: Collection<String>,
    busy: Boolean,
    contentPadding: PaddingValues,
    onBack: () -> Unit,
    /** Save it on this broker symbol, on Alert: a ready-made strategy never starts on Auto. */
    onUse: (Strategy) -> Unit,
    onEdit: (StrategyBuilder.Draft) -> Unit,
) {
    var chosen by remember(s.id) { mutableStateOf<String?>(null) }
    var tf by remember(s.id) { mutableStateOf(LibraryWords.leadTimeframe(s)) }
    val marketList = MARKET_ORDER.filter { s.forMarket(it) }
    var market by remember(s.id) { mutableStateOf(LibraryWords.lead(s)?.symbol?.takeIf { it in marketList } ?: marketList.firstOrNull() ?: "XAUUSD") }
    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            TextButton(onClick = onBack) { Text("‹ Ready-made strategies") }
            Text(s.name, style = MaterialTheme.typography.headlineMedium)
            Text("${s.family} · ${LibraryWords.timeframesLine(s)} candles", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            LibraryWords.confirmationBadge(s)?.let { badge ->
                Surface(
                    shape = RoundedCornerShape(Radius.chip),
                    color = MaterialTheme.colorScheme.primary.copy(alpha = 0.12f),
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)),
                ) {
                    Text(
                        "$badge · waits for confirmation before entry",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
                    )
                }
            }
            Text(s.line, style = MaterialTheme.typography.bodyLarge)
            WorkspaceCard { for (h in s.how) Text("• $h", style = MaterialTheme.typography.bodyMedium) }
            Hint(s.origin)
            SectionTitle("Out-of-sample test by market") { WhyLink("Past candles after spread and swap, split into two halves and checked against a multiple-testing deflated Sharpe gate.", "Results") }
            val held = s.offered.filter { s.byTimeframe.isEmpty() || s.resultOn(market, it) != null }
            LibraryChoices("Market", marketList, market, { MARKET_LABEL[it] ?: it }, "library-market") {
                market = it; chosen = null
                if (s.byTimeframe.isNotEmpty() && s.resultOn(it, tf) == null) s.bestOn(it)?.let { best -> tf = best.timeframe }
            }
            LibraryChoices("Timeframe", held, tf, { it }, "library-tf") { tf = it; chosen = null }
            val r = s.resultOn(market, tf)
            val label = MARKET_LABEL[market] ?: market
            val sym = LibraryWords.brokerSymbol(market, broker)
            val offered = sym != null && markets.allows(sym)
            WorkspaceCard {
                if (r == null || r.verdict == "no_history") {
                    Text("$label · $tf", style = MaterialTheme.typography.titleSmall)
                    Text(LibraryWords.verdict("no_history"), style = MaterialTheme.typography.labelMedium, color = LibraryWords.verdictColour("no_history"))
                    Hint("There are no $tf candles for $label to test it on yet, so there is no result. Test it in the builder before you use it.")
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("${r.label} · ${r.timeframe}", style = MaterialTheme.typography.titleSmall)
                            Text(LibraryWords.verdict(r.shown), style = MaterialTheme.typography.labelMedium, color = LibraryWords.verdictColour(r.shown))
                        }
                        Text(StrategyLabWords.r(r.totalR), style = MaterialTheme.typography.titleMedium, color = moneyColour(r.totalR))
                    }
                    Text("${r.trades} trades · ${if (r.trades > 0) "${(100.0 * r.wins / r.trades).toInt()}% won" else "none"} · profit factor ${"%.2f".format(Locale.UK, r.profitFactor)} · worst run ${StrategyLabWords.r(-r.maxDrawdownR)}",
                        style = MaterialTheme.typography.bodySmall)
                    ResultCurve(r.curve, Modifier.fillMaxWidth().height(56.dp))
                    WinLossBar(r.wins, r.trades - r.wins)
                    HalvesLine(r.firstHalfR, r.firstHalfTrades, r.secondHalfR, r.secondHalfTrades)
                    Hint("${r.timeframe} · ${LibraryWords.period(r)} · ${LibraryWords.costsLine(r)}")
                    if (!r.proven) Hint(LibraryWords.NOT_PROVEN)
                }
                if (offered) ChoiceTile(title = (if (chosen == sym) "✓ " else "") + "Use it on $label, $tf", detail = sym!!, selected = chosen == sym,
                    onClick = { chosen = sym }, modifier = Modifier.testTag("library-use-$market"))
                else Hint(if (sym == null) "This broker does not list $label." else "$label is not offered in this app.")
            }
            Text("Best timeframe on each market", style = MaterialTheme.typography.titleSmall)
            WorkspaceCard {
                for (m in marketList) {
                    val best = s.bestOn(m)
                    Row(Modifier.fillMaxWidth().heightIn(min = MinTap).clickable { market = m; best?.let { tf = it.timeframe }; chosen = null }
                        .testTag("library-best-$m"), verticalAlignment = Alignment.CenterVertically) {
                        Text(MARKET_LABEL[m] ?: m, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                        if (best == null) Text(LibraryWords.verdict("no_history"), style = MaterialTheme.typography.labelMedium, color = LibraryWords.verdictColour("no_history"))
                        else Text("${best.timeframe} · ${LibraryWords.shortR(best.totalR)} · ${LibraryWords.verdict(best.shown)}",
                            style = MaterialTheme.typography.labelMedium, color = LibraryWords.verdictColour(best.shown))
                    }
                }
            }
        }
        val sym = chosen
        Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (sym != null) {
                Hint(RunMode.ALERT.sentence)
                BottomPrimary("Try on Alert", enabled = !busy, tag = "library-save") { onUse(LibraryWords.trial(s, sym, tf = tf)) }
                val draft = StrategyBuilder.fromStrategy(LibraryWords.strategyFor(s, sym, tf = tf))
                if (draft != null) OutlinedButton(enabled = !busy, onClick = { onEdit(draft.copy(id = null)) },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("library-edit")) { Text("Change it first") }
                else Hint("The builder cannot change this one yet. Try it as it is.")
            } else Hint("Choose a market above to use it.")
        }
    }
}

/** One row of choices (timeframes or markets), the chosen one marked. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LibraryChoices(title: String, options: List<String>, chosen: String, label: (String) -> String, tag: String, onPick: (String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(title, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (o in options) FilterChip(selected = o == chosen, onClick = { onPick(o) }, label = { Text(label(o), maxLines = 1) },
                modifier = Modifier.heightIn(min = MinTap).testTag("$tag-$o"))
        }
    }
}
