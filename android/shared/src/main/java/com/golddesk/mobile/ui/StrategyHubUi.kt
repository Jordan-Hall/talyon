package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.util.Locale
import com.golddesk.mobile.data.DefaultMarkets

private fun packChipLabel(sym: String): String = when (sym.uppercase(Locale.ROOT)) {
    "XAUUSD" -> "Gold"
    "XAGUSD" -> "Silver"
    "BTCUSD" -> "BTC"
    "ETHUSD" -> "ETH"
    "NAS100" -> "NAS100"
    "GER40" -> "DAX"
    "SP500" -> "S&P 500"
    else -> sym.uppercase(Locale.ROOT)
}

private val AI_GOAL_CHIPS: List<Pair<String, Triple<String, String, String>>> = listOf(
    "Smooth Gold London" to Triple("Smooth low drawdown Gold London session trend", "XAUUSD", "H1"),
    "Gold NY Sweep" to Triple("Gold New York liquidity sweep and structure shift", "XAUUSD", "M30"),
    "BTC Trend Runner" to Triple("Bitcoin trend following with trailing stop and high R:R", "BTCUSD", "H4"),
    "DAX Breakout" to Triple("DAX London range breakout with higher timeframe filter", "GER40", "H1"),
    "NAS100 Momentum" to Triple("Nasdaq NY session FVG retest and momentum trend", "NAS100", "H1"),
    "FX Swing Trend" to Triple("EURUSD London swing trend with steady risk", "EURUSD", "H4"),
)

/** Clean equity curve sparkline drawn from any gd-core R curve (packs or AI discovery). */
@Composable
internal fun MiniEquitySparkline(
    curve: List<Double>,
    modifier: Modifier = Modifier.fillMaxWidth().height(48.dp),
) {
    val lineColor = when {
        curve.isEmpty() -> MaterialTheme.colorScheme.onSurfaceVariant
        curve.last() > 0.0 -> ProfitGreen
        curve.last() < 0.0 -> LossRed
        else -> WarnAmber
    }
    val zeroColor = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f)
    Canvas(modifier) {
        if (curve.size < 2) return@Canvas
        val minV = minOf(0.0, curve.minOrNull() ?: 0.0)
        val maxV = maxOf(0.0, curve.maxOrNull() ?: 1.0)
        val span = (maxV - minV).coerceAtLeast(1e-6)
        val w = size.width
        val h = size.height
        val pad = 4.dp.toPx()
        fun yOf(v: Double) = (h - pad - ((v - minV) / span) * (h - 2 * pad)).toFloat()

        val y0 = yOf(0.0)
        drawLine(zeroColor, Offset(0f, y0), Offset(w, y0), strokeWidth = 1.dp.toPx())

        val line = Path()
        val fill = Path()
        curve.forEachIndexed { idx, v ->
            val x = (idx.toFloat() / (curve.size - 1)) * w
            val y = yOf(v)
            if (idx == 0) {
                line.moveTo(x, y)
                fill.moveTo(x, y0)
                fill.lineTo(x, y)
            } else {
                line.lineTo(x, y)
                fill.lineTo(x, y)
            }
        }
        fill.lineTo(w, y0)
        fill.close()
        drawPath(fill, Brush.verticalGradient(listOf(lineColor.copy(alpha = 0.24f), Color.Transparent)))
        drawPath(line, lineColor, style = Stroke(width = 2.dp.toPx(), cap = StrokeCap.Round))
    }
}

/** Compact Regime Health badge rendered on live strategy cards. */
@Composable
internal fun RegimeHealthPill(health: RegimeHealth) {
    val (color, label) = when (health.status) {
        "paused" -> LossRed to "⏸ Auto-paused (${health.consecutiveLosses}L)"
        "caution" -> WarnAmber to "▲ Watch (${health.consecutiveLosses}L)"
        else -> ProfitGreen to "● Guard OK"
    }
    Surface(
        shape = RoundedCornerShape(Radius.chip),
        color = color.copy(alpha = 0.12f),
        border = BorderStroke(1.dp, color.copy(alpha = 0.5f)),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = color,
            modifier = Modifier.padding(horizontal = 7.dp, vertical = 2.dp),
        )
    }
}

/**
 * Tab 2: Auto-ranked Market Backtest Packs powered directly by `gd-core` `/strategies/packs`.
 * Zero 7-step forms: pick a market, inspect the combined equity curve and stats,
 * and tap once to load either the diversified Backtest Pack or any individual setup on Alert.
 */
@Composable
internal fun MarketPacksTab(
    packs: List<MarketPack>,
    loading: Boolean,
    brokerSymbols: Collection<String>,
    busy: Boolean,
    onAddStrategy: (Strategy) -> Unit,
    onAddPack: (MarketPack, List<Strategy>) -> Unit,
    onQuickTune: (Strategy) -> Unit,
    onBrowseFullLibrary: () -> Unit,
) {
    var selectedSymbol by remember(packs) { mutableStateOf(packs.firstOrNull()?.symbol ?: DefaultMarkets.FIRST) }
    val activePack = packs.firstOrNull { it.symbol == selectedSymbol } ?: packs.firstOrNull()

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Hint("These made money after spread and swap in both halves of their history and in the last 30% held back. That is not proof: none passes the full test that counts everything tried. Each starts on Alert.")

        if (loading && packs.isEmpty()) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Hint("Loading backtest packs…")
            return
        }
        if (packs.isEmpty()) {
            WorkspaceCard {
                Text("Packs loading", style = MaterialTheme.typography.titleSmall)
                Hint("Connect an MT5 account or browse the full strategy library below.")
                OutlinedButton(onClick = onBrowseFullLibrary, modifier = Modifier.fillMaxWidth()) {
                    Text("Browse full strategy library")
                }
            }
            return
        }

        // Market selector strip
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (pack in packs) {
                val labelText = "${packChipLabel(pack.symbol)} (${pack.setups.size})"
                FilterChip(
                    selected = pack.symbol == activePack?.symbol,
                    onClick = { selectedSymbol = pack.symbol },
                    label = { Text(labelText, maxLines = 1) },
                    modifier = Modifier.heightIn(min = MinTap),
                )
            }
        }

        activePack?.let { pack ->
            val resolvedSym = BrandSymbols.resolve(pack.symbol, brokerSymbols) ?: pack.symbol
            val packMembers = pack.setups.filter { it.libraryId in pack.packIds }
            val packStrategies = packMembers.map { s ->
                s.strategy.copy(
                    id = StrategyBuilder.newId(),
                    symbols = listOf(resolvedSym),
                    enabled = true,
                    alert = true,
                )
            }

            // Hero 1-Tap Diversified Pack Card
            WorkspaceCard {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                    Column(Modifier.weight(1f)) {
                        Text("${pack.label} Backtest Pack (${packMembers.size})", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                        Text(
                            "${pack.bothHalvesCount} both-half setups tested · diversified across ${packMembers.map { it.family }.distinct().size} styles",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Surface(
                        shape = RoundedCornerShape(Radius.chip),
                        color = ProfitGreen.copy(alpha = 0.14f),
                    ) {
                        Text(
                            String.format(Locale.UK, "+%.1fR", pack.packTotalR),
                            style = MaterialTheme.typography.titleSmall,
                            color = ProfitGreen,
                            fontWeight = FontWeight.Bold,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                        )
                    }
                }
                if (pack.packCurve.size >= 2) {
                    MiniEquitySparkline(pack.packCurve, Modifier.fillMaxWidth().height(60.dp))
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    StatMini("Avg PF", String.format(Locale.UK, "%.2f", pack.packAvgPf))
                    StatMini("Worst DD", String.format(Locale.UK, "%.1fR", pack.packMaxDdR))
                    StatMini("Risk / trade", "0.5%")
                    StatMini("Auto-Pause", "4L / 3R")
                }
                Button(
                    enabled = !busy && packStrategies.isNotEmpty(),
                    onClick = { onAddPack(pack, packStrategies) },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) {
                    Text("Load ${pack.label} Pack (${packMembers.size} · Alert)")
                }
            }

            SectionTitle("Auto-Ranked ${pack.label} Setups")
            for (setup in pack.setups) {
                val readyStrategy = setup.strategy.copy(
                    id = StrategyBuilder.newId(),
                    symbols = listOf(resolvedSym),
                    enabled = true,
                    alert = true,
                )
                PackSetupCard(
                    setup = setup,
                    busy = busy,
                    onAdd = { onAddStrategy(readyStrategy) },
                    onTune = { onQuickTune(readyStrategy) },
                )
            }
        }

        OutlinedButton(onClick = onBrowseFullLibrary, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
            Text("Open the strategy library")
        }
    }
}

@Composable
private fun PackSetupCard(
    setup: PackSetup,
    busy: Boolean,
    onAdd: () -> Unit,
    onTune: () -> Unit,
) {
    WorkspaceCard {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f)) {
                Text("${setup.name} · ${setup.timeframe}", style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(setup.family, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            val badgeColor = if (setup.holds) ProfitGreen else WarnAmber
            Surface(shape = RoundedCornerShape(Radius.chip), color = badgeColor.copy(alpha = 0.14f)) {
                Text(
                    if (setup.holds) "● Both Halves" else "▲ Positive",
                    style = MaterialTheme.typography.labelSmall,
                    color = badgeColor,
                    modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp),
                )
            }
        }
        Text(setup.line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (setup.curve.size >= 2) {
            MiniEquitySparkline(setup.curve, Modifier.fillMaxWidth().height(42.dp))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            StatMini("Net R", String.format(Locale.UK, "%+.1fR", setup.totalR), if (setup.totalR >= 0) ProfitGreen else LossRed)
            StatMini("PF", String.format(Locale.UK, "%.2f", setup.profitFactor))
            StatMini("Win %", String.format(Locale.UK, "%.0f%%", setup.winRatePct))
            StatMini("Max DD", String.format(Locale.UK, "%.1fR", setup.maxDrawdownR))
            StatMini("Trades", setup.trades.toString())
        }
        Text(
            String.format(Locale.UK, "1st half %+.1fR · 2nd half %+.1fR", setup.firstHalfR, setup.secondHalfR),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(enabled = !busy, onClick = onAdd, modifier = Modifier.weight(1f).heightIn(min = 40.dp)) {
                Text("Add (Alert)")
            }
            OutlinedButton(enabled = !busy, onClick = onTune, modifier = Modifier.heightIn(min = 40.dp)) {
                Text("Quick Tune")
            }
        }
    }
}

/**
 * Tab 3: AI Multi-Candidate Strategy Finder powered by `gd-core` `POST /ai/strategy/discover`.
 * Generates 5–6 diverse candidates, backtests EVERY one on real broker history, and ranks
 * the winners with live equity curves — zero 7-step forms!
 */
@Composable
internal fun AiDiscoveryTab(
    session: CoreSession,
    availableMarkets: List<String>,
    brokerSymbols: Collection<String>,
    busy: Boolean,
    onAddStrategy: (Strategy) -> Unit,
    onQuickTune: (Strategy) -> Unit,
    onError: (Throwable) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val defaultSym = remember(availableMarkets) { availableMarkets.firstOrNull() ?: DefaultMarkets.FIRST }
    var prompt by remember { mutableStateOf("") }
    var symbol by remember(defaultSym) { mutableStateOf(defaultSym) }
    var timeframe by remember { mutableStateOf("H1") }
    var style by remember { mutableStateOf("smooth") }
    var riskPct by remember { mutableStateOf(0.5) }
    var searching by remember { mutableStateOf(false) }
    var result by remember { mutableStateOf<DiscoverResponse?>(null) }

    fun runDiscover(overridePrompt: String? = null, overrideSym: String? = null, overrideTf: String? = null) {
        if (searching) return
        val p = (overridePrompt ?: prompt).trim()
        val targetSym = BrandSymbols.resolve(overrideSym ?: symbol, brokerSymbols) ?: (overrideSym ?: symbol)
        val tf = overrideTf ?: timeframe
        searching = true
        scope.launch {
            try {
                val aiCfg = com.golddesk.mobile.engine.AiSettingsStore.load(context)
                result = session.client.discoverStrategies(
                    prompt = p.ifBlank { "$style $targetSym $tf strategy" },
                    symbol = targetSym,
                    timeframe = tf,
                    style = style,
                    riskPct = riskPct,
                    ai = aiCfg,
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                onError(e)
            } finally {
                searching = false
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        WorkspaceCard {
            Text("AI Strategy Finder", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
            Hint("Describe what you want or tap a goal below. The engine builds up to 6 diverse strategies, backtests every single one on live broker candles, and sorts them by out-of-sample results.")

            // 1-tap goal chips
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((chipTitle, triple) in AI_GOAL_CHIPS) {
                    val (goalPrompt, goalSym, goalTf) = triple
                    FilterChip(
                        selected = prompt == goalPrompt,
                        onClick = {
                            prompt = goalPrompt
                            symbol = goalSym
                            timeframe = goalTf
                            runDiscover(goalPrompt, goalSym, goalTf)
                        },
                        label = { Text(chipTitle, maxLines = 1) },
                    )
                }
            }

            OutlinedTextField(
                value = prompt,
                onValueChange = { prompt = it },
                label = { Text("Goal (plain English)") },
                placeholder = { Text("e.g. Smooth Gold London trend with tight drawdown") },
                minLines = 2,
                maxLines = 4,
                modifier = Modifier.fillMaxWidth(),
            )

            // Compact Market + Timeframe + Style chips
            val marketChoices = (DefaultMarkets.LIST + "XAUUSD" + availableMarkets).distinct()
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (m in marketChoices) {
                    FilterChip(
                        selected = symbol.equals(m, ignoreCase = true),
                        onClick = { symbol = m },
                        label = { Text(packChipLabel(m)) },
                    )
                }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (tf in listOf("M15", "M30", "H1", "H4")) {
                    FilterChip(selected = timeframe == tf, onClick = { timeframe = tf }, label = { Text(tf) })
                }
                for ((stKey, stLabel) in listOf("smooth" to "Smooth DD", "trend" to "High R:R")) {
                    FilterChip(selected = style == stKey, onClick = { style = stKey }, label = { Text(stLabel) })
                }
            }

            Button(
                enabled = !searching,
                onClick = { runDiscover() },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) {
                Text(if (searching) "Generating & backtesting candidates…" else "Generate & Backtest Setups")
            }
            if (searching) LinearProgressIndicator(Modifier.fillMaxWidth())
        }

        result?.let { resp ->
            WorkspaceCard {
                Text(resp.summary, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                Text(
                    "Engine: ${resp.engine} · ${resp.symbol} ${resp.timeframe} · Auto-Pause guard enabled (4L / 3R)",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            resp.candidates.forEachIndexed { idx, c ->
                val isBest = resp.bestIndex == idx
                val ready = c.strategy.copy(id = StrategyBuilder.newId(), enabled = true, alert = true)
                WorkspaceCard {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                (if (isBest) "★ " else "") + c.label,
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = if (isBest) FontWeight.Bold else FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(c.styleTag, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                        }
                        val pillColor = when {
                            c.holds -> ProfitGreen
                            c.totalR > 0.0 -> WarnAmber
                            else -> LossRed
                        }
                        Surface(shape = RoundedCornerShape(Radius.chip), color = pillColor.copy(alpha = 0.14f)) {
                            Text(
                                when {
                                    c.holds -> "● Both Halves"
                                    c.totalR > 0.0 -> "▲ Positive"
                                    else -> "▼ Negative"
                                },
                                style = MaterialTheme.typography.labelSmall,
                                color = pillColor,
                                modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp),
                            )
                        }
                    }
                    Text(c.why, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (c.curve.size >= 2) {
                        MiniEquitySparkline(c.curve, Modifier.fillMaxWidth().height(46.dp))
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        StatMini("Net R", String.format(Locale.UK, "%+.1fR", c.totalR), if (c.totalR >= 0) ProfitGreen else LossRed)
                        StatMini("PF", String.format(Locale.UK, "%.2f", c.profitFactor))
                        StatMini("Win %", String.format(Locale.UK, "%.0f%%", c.winRatePct))
                        StatMini("Max DD", String.format(Locale.UK, "%.1fR", c.maxDrawdownR))
                        StatMini("Trades", c.trades.toString())
                    }
                    Text(
                        String.format(Locale.UK, "1st half %+.1fR · 2nd half %+.1fR", c.firstHalfR, c.secondHalfR),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(enabled = !busy, onClick = { onAddStrategy(ready) }, modifier = Modifier.weight(1f).heightIn(min = 40.dp)) {
                            Text(if (isBest) "Add #1 Tested (Alert)" else "Add (Alert)")
                        }
                        OutlinedButton(enabled = !busy, onClick = { onQuickTune(ready) }, modifier = Modifier.heightIn(min = 40.dp)) {
                            Text("Quick Tune")
                        }
                    }
                }
            }
        }
    }
}

/**
 * Market & Timeframe picker sheet when adding any ready-made strategy from the library.
 * Never silently forces a single pair (like GER30) behind the user's back — shows each
 * market's tested R result and lets the user pick one or multiple pairs + timeframe in 1 tap.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LibraryMarketPickerSheet(
    item: LibraryStrategy,
    brokerSymbols: Collection<String>,
    busy: Boolean,
    onAdd: (List<String>, String) -> Unit,
    onDismiss: () -> Unit,
) {
    val testedResults = remember(item) {
        item.results.sortedByDescending { it.totalR }
    }
    val initialMarket = remember(item) {
        testedResults.firstOrNull { it.verdict != "loses" }?.symbol
            ?: testedResults.firstOrNull()?.symbol
            ?: DefaultMarkets.FIRST
    }
    var selectedMarkets by remember(item) { mutableStateOf(setOf(initialMarket)) }
    // A timeframe is offered on a market only where it held up there.
    fun timeframesFor(markets: Set<String>): List<String> {
        val all = item.offered.ifEmpty { listOf(item.timeframe) }
        if (item.byTimeframe.isEmpty()) return all
        return all.filter { tf -> markets.all { m -> item.byTimeframe.any { it.symbol == m && it.timeframe == tf } } }
    }
    val timeframes = timeframesFor(selectedMarkets)
    var selectedTf by remember(item) {
        mutableStateOf(
            testedResults.firstOrNull { it.symbol == initialMarket }?.timeframe?.takeIf { it in timeframes }
                ?: item.timeframe,
        )
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(item.name, style = MaterialTheme.typography.headlineSmall)
            Hint("Choose which market(s) and timeframe you want to run this on. Starts safely on Alert.")

            Text("Markets (pick one or more)", style = MaterialTheme.typography.labelLarge)
            val allCanonical = remember(item) {
                testedResults.map { it.symbol }.distinct().ifEmpty { listOf(initialMarket) }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (sym in allCanonical) {
                    val res = testedResults.firstOrNull { it.symbol.equals(sym, ignoreCase = true) }
                    val rSuffix = res?.let { " ${LibraryWords.shortR(it.totalR)}" }.orEmpty()
                    val picked = sym in selectedMarkets
                    FilterChip(
                        selected = picked,
                        onClick = {
                            val next = if (picked && selectedMarkets.size > 1) selectedMarkets - sym else selectedMarkets + sym
                            // Markets with no timeframe in common cannot be added together.
                            selectedMarkets = if (timeframesFor(next).isEmpty()) setOf(sym) else next
                            val offered = timeframesFor(selectedMarkets)
                            if (selectedTf !in offered) selectedTf = offered.firstOrNull() ?: item.timeframe
                        },
                        label = { Text("${packChipLabel(sym)}$rSuffix", maxLines = 1) },
                    )
                }
            }

            if (timeframes.size > 1) {
                Text("Timeframe", style = MaterialTheme.typography.labelLarge)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (tf in timeframes) {
                        FilterChip(
                            selected = selectedTf == tf,
                            onClick = { selectedTf = tf },
                            label = { Text(tf) },
                        )
                    }
                }
            }

            val resolvedPreview = selectedMarkets.map { BrandSymbols.resolve(it, brokerSymbols) ?: it }
            Text(
                "Will run on: ${resolvedPreview.joinToString(" · ")} ($selectedTf · Alert)",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )

            Button(
                enabled = !busy && selectedMarkets.isNotEmpty(),
                onClick = { onAdd(resolvedPreview, selectedTf) },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) {
                Text("Add on Alert (${resolvedPreview.size} ${if (resolvedPreview.size == 1) "market" else "markets"})")
            }
        }
    }
}

/**
 * Single-screen Quick Tuner bottom sheet — replaces the 7-step form for 95% of edits:
 * Markets/Pairs, Risk %, Target R, Trading Session, and Auto-Pause Regime Guard in 1 tap.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun QuickStrategyTunerSheet(
    strategy: Strategy,
    brokerSymbols: Collection<String> = emptyList(),
    busy: Boolean,
    onSave: (Strategy) -> Unit,
    onAdvancedEdit: (() -> Unit)? = null,
    onDismiss: () -> Unit,
) {
    var name by remember(strategy) { mutableStateOf(strategy.name) }
    var selectedSymbols by remember(strategy) { mutableStateOf(strategy.symbols.ifEmpty { listOf(DefaultMarkets.FIRST) }) }
    var riskPct by remember(strategy) { mutableStateOf(strategy.riskPct.coerceIn(0.1, 3.0)) }
    var tpR by remember(strategy) { mutableStateOf(strategy.tpR) }
    var sessionKey by remember(strategy) {
        mutableStateOf(
            when {
                strategy.session.startMinute == 7 * 60 && strategy.session.endMinute == 16 * 60 -> "london"
                strategy.session.startMinute == 13 * 60 && strategy.session.endMinute == 21 * 60 -> "ny"
                strategy.session.startMinute == 7 * 60 && strategy.session.endMinute == 20 * 60 -> "london_ny"
                else -> "all"
            },
        )
    }
    var pauseLosses by remember(strategy) { mutableStateOf(if (strategy.autoPauseLosses > 0) strategy.autoPauseLosses else 4) }
    var revGuard by remember(strategy) { mutableStateOf(strategy.reversalGuard) }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Quick Tune", style = MaterialTheme.typography.headlineSmall)
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text("Strategy name") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )

            Text("Markets / Pairs (tap to switch or combine)", style = MaterialTheme.typography.labelLarge)
            val pairChoices = remember(strategy, brokerSymbols) {
                val canonical = listOf("XAUUSD", "BTCUSD", "NAS100", "GER40", "SP500", "EURUSD", "GBPUSD", "USDJPY")
                    .map { BrandSymbols.resolve(it, brokerSymbols) ?: it }
                (selectedSymbols + canonical).distinct()
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (sym in pairChoices) {
                    val picked = sym in selectedSymbols
                    FilterChip(
                        selected = picked,
                        onClick = {
                            selectedSymbols = if (picked && selectedSymbols.size > 1) selectedSymbols - sym
                            else if (picked) selectedSymbols
                            else selectedSymbols + sym
                        },
                        label = { Text(packChipLabel(sym), maxLines = 1) },
                    )
                }
            }

            Text("Risk per trade", style = MaterialTheme.typography.labelLarge)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (r in listOf(0.25, 0.5, 1.0, 2.0)) {
                    FilterChip(
                        selected = kotlin.math.abs(riskPct - r) < 0.05,
                        onClick = { riskPct = r },
                        label = { Text("${r}%") },
                        modifier = Modifier.weight(1f),
                    )
                }
            }

            if (strategy.tpR > 0.0) {
                Text("Profit target (R multiple)", style = MaterialTheme.typography.labelLarge)
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (t in listOf(1.5, 2.0, 2.5, 3.0)) {
                        FilterChip(
                            selected = kotlin.math.abs(tpR - t) < 0.05,
                            onClick = { tpR = t },
                            label = { Text("${t}R") },
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }

            Text("Active session (UTC)", style = MaterialTheme.typography.labelLarge)
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, lbl) in listOf("all" to "All day", "london" to "London", "ny" to "New York", "london_ny" to "London + NY")) {
                    FilterChip(selected = sessionKey == k, onClick = { sessionKey = k }, label = { Text(lbl) })
                }
            }

            Text("Auto-Pause Guard (switches Auto → Alert on losing streak)", style = MaterialTheme.typography.labelLarge)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((n, lbl) in listOf(0 to "Off", 3 to "3 losses", 4 to "4 losses", 5 to "5 losses")) {
                    FilterChip(
                        selected = pauseLosses == n,
                        onClick = { pauseLosses = n },
                        label = { Text(lbl, maxLines = 1) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }

            SwitchLine(
                title = "Smart reversal protection",
                sentence = if (revGuard?.enabled == true) "Watches closed candles once in profit (${revGuard!!.timeframe} · +${plainNumber(revGuard!!.minProfitR)}R · ${reversalActionLabel(revGuard!!.action)})." else "Follows account default (tap to enable custom reversal protection for this strategy).",
                checked = revGuard?.enabled == true,
                enabled = !busy,
            ) { on ->
                revGuard = if (on) (revGuard ?: com.golddesk.mobile.data.ReversalGuardRule(enabled = true)).copy(enabled = true) else null
            }
            if (revGuard?.enabled == true) {
                ReversalGuardFields(rule = revGuard!!, enabled = !busy) { revGuard = it }
            }

            Button(
                enabled = !busy && name.isNotBlank() && selectedSymbols.isNotEmpty(),
                onClick = {
                    val (startM, endM) = when (sessionKey) {
                        "london" -> 7 * 60 to 16 * 60
                        "ny" -> 13 * 60 to 21 * 60
                        "london_ny" -> 7 * 60 to 20 * 60
                        else -> 0 to 0
                    }
                    val updated = strategy.copy(
                        name = name.trim().take(60),
                        symbols = selectedSymbols,
                        riskPct = riskPct,
                        tpR = tpR,
                        session = strategy.session.copy(startMinute = startM, endMinute = endM),
                        autoPauseLosses = pauseLosses,
                        autoPauseDrawdownR = if (pauseLosses > 0) 3.0 else 0.0,
                        reversalGuard = revGuard,
                    )
                    onSave(updated)
                },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) {
                Text("Save Strategy")
            }
            if (onAdvancedEdit != null) {
                TextButton(onClick = onAdvancedEdit, modifier = Modifier.fillMaxWidth()) {
                    Text("Open full rule editor (advanced)")
                }
            }
        }
    }
}

@Composable
private fun StatMini(label: String, value: String, valueColor: Color = MaterialTheme.colorScheme.onSurface) {
    Column(horizontalAlignment = Alignment.Start) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = valueColor)
    }
}
