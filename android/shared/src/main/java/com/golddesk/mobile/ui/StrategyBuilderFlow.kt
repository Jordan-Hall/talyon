package com.golddesk.mobile.ui

import com.golddesk.mobile.data.RunMode
import com.golddesk.mobile.data.withMode

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.LayeringWords
import com.golddesk.mobile.data.WithTrade
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Markets
import com.golddesk.mobile.data.StrategyBuilder
import com.golddesk.mobile.data.StrategyPlan
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The builder's steps, one question each. */
internal enum class BuildStep(val question: String, val line: String) {
    MARKET("Market and candles", "It trades one market. Entry candles find the setup; trend candles, if you want them, decide which way it may trade."),
    ENTRY("When does it buy or sell?", "Pick an entry. Each one is filled in; change a setting only if you want to."),
    CONFIRM("What must agree first?", "Checks the signal candle must pass before it trades. None is fine."),
    STOP("Stop and target", "Where it gets out, set at the broker with every trade."),
    EXITS("How does it manage the trade?", "Each is off until you turn it on."),
    RISK("How much to risk?", "The loss if the stop is hit, as a share of the account, and when it may trade."),
    TEST("Test it on recent candles", "See what it would have done before it trades real money."),
}

/** "A new candle every hour": what each timeframe means in a few words. */
internal fun timeframeWords(tf: String): String = when (tf) {
    "M1" -> "Every minute: many signals, mostly noise."
    "M5" -> "Every 5 minutes: busy, for watching closely."
    "M15" -> "Every 15 minutes: a handful of signals a day."
    "M30" -> "Every 30 minutes: a few signals a day."
    "H1" -> "Every hour: a few signals a week to a day."
    "H4" -> "Every 4 hours: slower, fewer and bigger moves."
    "D1" -> "Once a day: a few signals a month."
    else -> ""
}

/**
 * Making or editing a strategy, one question per screen with Back and Next.
 * Every step starts filled in, so Next all the way makes a working strategy.
 * Test it replays a switched-off copy that is removed straight after, so a
 * test never changes what runs. It ends with Save strategy (off) or Turn on.
 */
@Composable
internal fun StrategyBuilderFlow(
    session: CoreSession,
    start: StrategyBuilder.Draft,
    editing: Boolean,
    markets: Markets,
    watched: List<String>,
    label: (String) -> String,
    armed: Boolean,
    contentPadding: PaddingValues,
    onError: (Throwable) -> Unit,
    /** Read from words or Pine: opens at the review, replays at once, and saves only switched off. */
    fromRead: Boolean = false,
    /** A ready-made strategy changed first: it saves Off or on Alert, never on Auto. */
    fromLibrary: Boolean = false,
    /** The account runs every strategy on its own Trade management (Settings). */
    accountForAll: Boolean = false,
    /** Whether the account's break-even or trailing is on for these markets; null when not known. */
    accountMoves: (List<String>) -> Boolean? = { null },
    /** The choice of ways to build one, over the first step. */
    ways: @Composable () -> Unit = {},
    /** Finished: the saved strategy's id (null when cancelled) and what to tell the owner. */
    onDone: (String?, String?) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var d by remember(start) { mutableStateOf(start) }
    var step by remember(start) { mutableStateOf(if (fromRead) BuildStep.TEST else if (editing) BuildStep.ENTRY else BuildStep.MARKET) }
    var busy by remember { mutableStateOf(false) }
    var testing by remember { mutableStateOf(false) }
    // The test starts from the connected account's balance when known, else 10,000.
    var money by remember { mutableStateOf(com.golddesk.mobile.data.BacktestMoneySettings(com.golddesk.mobile.data.BacktestMoneySettings.startFor(session.state?.balance))) }
    var moneyOk by remember { mutableStateOf(true) }
    var testedMoney by remember { mutableStateOf<com.golddesk.mobile.data.BacktestMoneySettings?>(null) }
    var test by remember { mutableStateOf<Backtest?>(null) }
    var tested by remember { mutableStateOf<StrategyBuilder.Draft?>(null) }
    var asking by remember { mutableStateOf(false) }
    var pick by remember { mutableStateOf(RunMode.ALERT) }
    var optimising by remember { mutableStateOf(false) }
    var optimised by remember { mutableStateOf<com.golddesk.mobile.data.Optimised?>(null) }
    var optimisedFor by remember { mutableStateOf<StrategyBuilder.Draft?>(null) }
    /** The engine's own answer for the draft as it stands: null while asking or when it accepts it. */
    var engineSays by remember { mutableStateOf<String?>(null) }
    val steps = BuildStep.values()
    // A mix the engine refuses is taken apart as soon as it appears (see reconcile).
    LaunchedEffect(d) { val r = StrategyBuilder.reconcile(d); if (r != d) d = r }
    // The engine checks every change, so Save is never where a problem shows up first.
    LaunchedEffect(d) {
        engineSays = null
        if (StrategyBuilder.problem(d.copy(name = d.name.ifBlank { "x" })) != null) return@LaunchedEffect
        delay(400)
        try {
            val c = session.client.checkStrategy(StrategyBuilder.toStrategy(d.copy(name = d.name.ifBlank { "x" })))
            engineSays = if (c.ok) null else (c.problem ?: "This mix of settings cannot run.")
        } catch (e: CancellationException) { throw e } catch (_: Exception) { /* an older engine without the check: the local rules still apply */ }
    }
    val problem = StrategyBuilder.problem(d) ?: engineSays

    fun back() { if (step.ordinal == 0) onDone(null, null) else step = steps[step.ordinal - 1] }
    BackHandler { back() }

    fun save(mode: RunMode?) {
        busy = true
        scope.launch {
            try {
                val fresh = session.client.settings()
                val base = d.id?.let { id -> fresh.strategies.firstOrNull { it.id == id } }
                val st = StrategyBuilder.toStrategy(d, base).let { if (mode != null) it.withMode(mode) else it }
                session.client.putSettingsPreservingChannels(StrategyBuilder.upsert(fresh, st))
                onDone(st.id, when { mode == RunMode.AUTO -> "${st.name} is on Auto"; mode == RunMode.ALERT -> "${st.name} is on Alert: it tells you, you place it"; editing -> "${st.name} saved"; else -> "${st.name} saved, off" })
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { busy = false }
        }
    }

    fun runTest() {
        busy = true; testing = true
        scope.launch {
            val st = StrategyBuilder.toStrategy(d.copy(id = d.id ?: "draft"))
            try {
                // Replayed as it stands, nothing saved: a test never changes what runs.
                test = session.client.testStrategy(st, d.market, money = money)
                tested = d; testedMoney = money
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                // An engine from before /strategies/test: a switched-off copy, removed again whatever happens.
                val copy = st.copy(id = "t" + StrategyBuilder.newId().drop(1), name = "${d.name} (test)".take(60))
                try {
                    session.client.putSettingsPreservingChannels(StrategyBuilder.upsert(session.client.settings(), copy))
                    test = session.client.backtest(copy.id, money = money)
                    tested = d; testedMoney = money
                } catch (e2: CancellationException) { throw e2 } catch (e2: Exception) { onError(e2) } finally {
                    runCatching { session.client.putSettingsPreservingChannels(StrategyBuilder.remove(session.client.settings(), copy.id)) }
                }
            } finally { busy = false; testing = false }
        }
    }

    fun runOptimise() {
        busy = true; optimising = true
        scope.launch {
            try {
                optimised = session.client.optimiseStrategy(StrategyBuilder.toStrategy(d.copy(id = d.id ?: "draft")), d.market)
                optimisedFor = d
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { busy = false; optimising = false }
        }
    }

    // A strategy read from words or Pine is replayed as soon as it opens (after the first settling of the draft).
    LaunchedEffect(Unit) { if (fromRead) { delay(700); if (!busy) runTest() } }

    /** [s] (a variation) taken into the draft, keeping its name, market, risk and hours. */
    fun apply(s: com.golddesk.mobile.data.Strategy) {
        val next = StrategyBuilder.fromStrategy(s) ?: return
        d = StrategyBuilder.reconcile(next.copy(id = d.id, name = d.name, market = d.market, riskPct = d.riskPct, session = d.session))
        optimised = null; optimisedFor = null; test = null; tested = null
    }

    if (asking) TurnOnSheet(
        StrategyLabWords.turnOn(StrategyLabWords.Row(d.id ?: "", d.name, d.markets, d.timeframe, false, null, null, null), armed),
        onConfirm = { asking = false; save(RunMode.AUTO) }, onDismiss = { asking = false },
    )

    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = { onDone(null, null) }, modifier = Modifier.testTag("builder-cancel")) { Text("✕ Cancel") }
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.End) {
                StepDots(step.ordinal, steps.size)
                Text("Step ${step.ordinal + 1} of ${steps.size}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Gap(0)
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(top = 8.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (step == BuildStep.MARKET) ways()
            Text(step.question, style = MaterialTheme.typography.headlineMedium, modifier = Modifier.testTag("builder-${step.name.lowercase()}"))
            Hint(step.line)
            when (step) {
                BuildStep.MARKET -> {
                    MarketStep(d.market, markets, watched, session.state?.specs?.keys.orEmpty(), label, also = d.alsoMarkets,
                        onAlso = { m -> d = d.copy(alsoMarkets = if (m in d.alsoMarkets) d.alsoMarkets - m else (d.alsoMarkets + m).take(7)) }) { m ->
                        val renamed = d.name == StrategyBuilder.draft(d.template, d.market, d.timeframe, label(d.market)).name
                        d = d.copy(market = m).let { if (renamed && !editing) it.copy(name = StrategyBuilder.draft(d.template, m, d.timeframe, label(m)).name) else it }
                    }
                    Text("Entry candles", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 8.dp).testTag("builder-timeframe"))
                    WhyLink("The chart it watches for the setup. It checks each time one of these candles closes.", "Timeframe")
                    for ((group, tfs) in listOf("Minutes" to listOf("M1", "M5", "M15", "M30"), "Hours" to listOf("H1", "H4"), "Days" to listOf("D1"))) {
                        SectionTitle(group)
                        Segments(tfs.map { it to it }, d.timeframe) { tf ->
                            val auto = d.name == StrategyBuilder.draft(d.template, d.market, d.timeframe, label(d.market)).name
                            d = StrategyBuilder.withEntryTimeframe(d, tf).let { if (auto && !editing) it.copy(name = StrategyBuilder.draft(d.template, d.market, tf, label(d.market)).name) else it }
                        }
                    }
                    Text(timeframeWords(d.timeframe), style = MaterialTheme.typography.bodyMedium)
                    WhyLink("Strategies run on M1 to D1. Chart-only timeframes, such as H2 or your own, cannot run one.", "Timeframes")
                    TrendCandles(d) { d = it }
                }
                BuildStep.ENTRY -> {
                    EntryStep(d) { next ->
                        val auto = d.name == StrategyBuilder.draft(d.template, d.market, d.timeframe, label(d.market)).name
                        d = if (auto && !editing && next.template != d.template) next.copy(name = StrategyBuilder.draft(next.template, d.market, d.timeframe, label(d.market)).name) else next
                    }
                    MoreTriggers(d) { d = it }
                }
                BuildStep.CONFIRM -> ConfirmStep(d) { d = it }
                BuildStep.STOP -> StopTargetEditor(d.stop, d.tpR, { d = d.copy(stop = it) }, { d = d.copy(tpR = it) }, d.target,
                    range = when (d.template) { "failed_break" -> d.on("aim_opposite"); "level_cluster" -> d.on("aim_cluster"); else -> null },
                    cluster = d.template == "level_cluster",
                    ownAim = when (d.template) { "vwap_fade" -> "VWAP"; "mw_second_top" -> "the middle line"; "mw_break", "mw_retest" -> "the pattern's height"; else -> null },
                    onRange = { far -> d = d.copy(values = d.values + ((if (d.template == "level_cluster") "aim_cluster" else "aim_opposite") to if (far) 1.0 else 0.0)) }) { d = d.copy(target = it) }
                BuildStep.EXITS -> ExitsStep(d, accountForAll) { d = it }
                BuildStep.RISK -> {
                    RiskChoice(d.riskPct) { d = d.copy(riskPct = it) }
                    SectionTitle("When it may trade")
                    val hours = d.session ?: com.golddesk.mobile.data.Session(days = if (StrategyBuilder.tradesWeekends(d.market)) List(7) { true } else listOf(true, true, true, true, true, false, false))
                    HoursEditor(hours, weekends = d.markets.any { StrategyBuilder.tradesWeekends(it) }) { d = d.copy(session = it) }
                    GuardsEditor(d.guards ?: StrategyBuilder.EntryGuards()) { d = d.copy(guards = it) }
                    OutlinedTextField(d.name, { d = d.copy(name = it.take(60)) }, label = { Text("Name") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences), modifier = Modifier.fillMaxWidth().testTag("builder-name"))
                }
                BuildStep.TEST -> {
                    WorkspaceCard {
                        val t = StrategyBuilder.template(d.template)
                        KeyValue(if (d.markets.size > 1) "Markets" else "Market", "${d.markets.joinToString(", ") { label(it) }} · enters on ${d.timeframe}" + (StrategyBuilder.trendOf(d)?.let { " · trend on ${it.timeframe}" } ?: ""))
                        KeyValue("Entry", (listOf(t?.title ?: d.template) + d.triggers.map { StrategyBuilder.template(it.template)?.title ?: it.template }).joinToString(" + ") +
                            if (d.triggers.isEmpty()) "" else if (d.combine == "any") " · any of these" else " · all within ${d.withinBars.coerceAtLeast(1)} candles")
                        KeyValue("Confirmations", if (d.confirmations.isEmpty()) "None" else d.confirmations.joinToString(" · ") { StrategyPlan.label(it) })
                        KeyValue("Stop and target", "${StrategyBuilder.toStrategy(d).entry.let { e -> "${StrategyLabWords.stopWords(d.stop, e)} · ${StrategyLabWords.targetWords(d.tpR, d.target, e)}" }}")
                        KeyValue("Exits", StrategyBuilder.toStrategy(d).let { st ->
                            if (accountForAll || st.usesAccountManagement) StrategyPlan.MANAGEMENT_ACCOUNT_LINE
                            else StrategyPlan.exitsLine(st.exits, StrategyPlan.accountRunsStops(st, accountForAll), accountMoves(st.symbols)) })
                        KeyValue("Risk", StrategyLabWords.riskLine(d.riskPct))
                    }
                    Text("Test before you turn it on. Results are past candles, after costs.", style = MaterialTheme.typography.bodyMedium)
                    MoneyControls(money, session.state?.currency.orEmpty(), enabled = !busy) { m, ok -> money = m; moneyOk = ok }
                    OutlinedButton(enabled = !busy && problem == null && moneyOk, onClick = { runTest() },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("builder-test")) {
                        Text(if (testing) "Testing…" else if (test != null && tested == d) "Test again" else "Test it")
                    }
                    test?.let { if (tested == d && testedMoney == money) TestResult(it, loadBars = engineReviewBars(session.client)) else Hint("You changed it since the test. Test it again.") }
                    SectionTitle("Find the best settings") { WhyLink("Tries other stops, targets and entry settings on the same candles. Each is picked on the earlier half and judged on the later half it was not picked on.", "Best settings") }
                    OutlinedButton(enabled = !busy && problem == null, onClick = { runOptimise() },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("builder-optimise")) {
                        Text(if (optimising) "Trying settings…" else "Find the best settings")
                    }
                    optimised?.let { o -> if (optimisedFor == d) OptimiseResult(o, onApply = { apply(it) }) else Hint("You changed it since. Find the best settings again.") }
                }
            }
            val stepIssue = stepProblem(step, d)
            if (stepIssue != null && step != BuildStep.TEST) Text("▲ $stepIssue", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
            if (problem != null && step == BuildStep.TEST) Text("▲ $problem", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
        }
        // The thumb zone: Back and Next, or the finish on the last step.
        Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (step == BuildStep.TEST) {
                if (fromRead) Hint(StrategyReadWords.SAVE_HINT)
                else if (!editing) {
                    // How it runs, chosen here: Off, Alert (tells you) or Auto (places itself, asks once).
                    ModeChoice(pick, enabled = !busy && problem == null, tag = "builder-mode", onMode = { pick = it },
                        modes = if (fromLibrary) listOf(RunMode.OFF, RunMode.ALERT) else RunMode.values().toList())
                    Hint(pick.sentence)
                }
                BottomPrimary(when { fromRead -> StrategyReadWords.saveLabel(); editing -> "Save strategy"; pick == RunMode.OFF -> "Save strategy · off"; pick == RunMode.ALERT -> "Save · Alert"; else -> "Save · Auto…" },
                    enabled = !busy && problem == null, tag = "builder-save") {
                    if (fromRead) save(RunMode.OFF) else if (editing) save(null)
                    else if (fromLibrary) save(if (pick == RunMode.AUTO) RunMode.ALERT else pick)
                    else if (pick == RunMode.AUTO) asking = true else save(pick)
                }
                OutlinedButton(onClick = { back() }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Back") }
            } else Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (step.ordinal > 0) OutlinedButton(onClick = { back() }, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Back") }
                val stepOk = stepProblem(step, d) == null
                androidx.compose.foundation.layout.Box(Modifier.weight(if (step.ordinal > 0) 1.6f else 1f)) {
                    BottomPrimary("Next", enabled = stepOk, tag = "builder-next") { step = steps[step.ordinal + 1] }
                }
            }
        }
    }
}

/** The markets to choose from as big tiles: the watched ones (this build's, when it is limited), or another by its broker name. */
@Composable
private fun MarketStep(selected: String, markets: Markets, watched: List<String>, broker: Collection<String>, label: (String) -> String,
                       also: List<String> = emptyList(), onAlso: (String) -> Unit = {}, onPick: (String) -> Unit) {
    // The index CFDs (SP500, NAS100, GER40) are offered too, under the broker's names, though no brand watches them.
    val indices = if (broker.isEmpty()) com.golddesk.mobile.data.BrandSymbols.INDICES
        else com.golddesk.mobile.data.BrandSymbols.indices(broker, markets.allowed).values.toList()
    val offered = (markets.offer((if (markets.restricted) markets.symbols else watched).distinct()) + if (markets.restricted) markets.optional else indices).distinct()
    for (m in offered) ChoiceTile(title = (if (m == selected) "✓ " else "") + label(m), detail = m, selected = m == selected, onClick = { onPick(m) })
    // The same strategy on more markets: each one is watched and traded on its own.
    val others = offered.filter { it != selected }
    if (others.isNotEmpty()) {
        SectionTitle("Also run it on")
        androidx.compose.foundation.layout.Row(Modifier.horizontalScroll(androidx.compose.foundation.rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (m in others) androidx.compose.material3.FilterChip(selected = m in also, onClick = { onAlso(m) }, label = { Text(label(m)) },
                modifier = Modifier.heightIn(min = MinTap).testTag("also-$m"))
        }
        Hint(if (also.isEmpty()) "Optional. One strategy can watch several markets, such as gold and the Nasdaq, and trades each on its own."
            else "Runs on ${(listOf(selected) + also).joinToString(", ") { label(it) }}. Its trade limit and risk apply to each market separately.")
    }
    if (!markets.restricted) {
        var typed by remember { mutableStateOf(if (selected in offered) "" else selected) }
        val known = broker.isEmpty() || broker.any { it.equals(typed, ignoreCase = true) }
        SectionTitle("Another market")
        OutlinedTextField(typed, { v ->
            typed = v.trim()
            val match = broker.firstOrNull { it.equals(typed, ignoreCase = true) } ?: typed.takeIf { broker.isEmpty() }
            if (match != null && match.matches(Regex("[A-Za-z0-9._+#-]{1,64}"))) onPick(match)
        }, label = { Text("Broker symbol, e.g. EURUSD") }, singleLine = true, isError = typed.isNotEmpty() && !known,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters), modifier = Modifier.fillMaxWidth())
        if (typed.isNotEmpty() && !known) Hint("This broker does not list $typed. Use its exact name, with any suffix.")
    }
}

/** Checks before each entry, folded under More options; each 0 or off is the engine's default. */
@Composable
private fun GuardsEditor(g: StrategyBuilder.EntryGuards, onChange: (StrategyBuilder.EntryGuards) -> Unit) {
    var open by remember { mutableStateOf(false) }
    TextButton(onClick = { open = !open }, modifier = Modifier.heightIn(min = MinTap).testTag("builder-guards")) {
        Text(if (g.changed > 0) "More options · ${g.changed} changed" else "More options")
    }
    if (!open) return
    SwitchLine("Skip the daily rollover", "No new entry in the minutes around the broker's daily rollover, when spreads widen.", g.rolloverGuard) {
        onChange(g.copy(rolloverGuard = it))
    }
    StepperLine("Skip a spread wider than", g.spreadGuardK, 0.5, 0.0, 20.0, sentence = "Times its usual spread. 0 is off.", unit = "x") {
        // 1 is the least the engine takes: a step below it is off, a step up from off is 1.
        onChange(g.copy(spreadGuardK = if (it > 0 && it < 1) (if (g.spreadGuardK >= 1) 0.0 else 1.0) else it))
    }
    StepperLine("Wait after the market opens", g.openGuardMinutes.toDouble(), 5.0, 0.0, 1440.0, sentence = "0 is off.", unit = " min") {
        onChange(g.copy(openGuardMinutes = it.toInt()))
    }
    StepperLine("Skip after a gap bigger than", g.gapGuardAtr, 0.1, 0.0, 20.0, sentence = "In ATR. 0 is off.", unit = " ATR") {
        onChange(g.copy(gapGuardAtr = it))
    }
    StepperLine("Size to a yearly volatility of", g.volTargetPct, 0.5, 0.0, 100.0, sentence = "Smaller trades when the market moves more. 0 is off.", unit = "%") {
        onChange(g.copy(volTargetPct = it))
    }
    StepperLine("Most leverage for that sizing", g.volMaxLeverage, 0.5, 0.0, 100.0, sentence = "Times equity. 0 is off.", unit = "x") {
        onChange(g.copy(volMaxLeverage = it))
    }
    StepperLine("Skip a tick burst above", g.tickVolGuardK, 0.5, 0.0, 20.0, sentence = "Times the usual volatility, from the last half hour of ticks. 0 is off.", unit = "x") {
        // 1 is the least the engine takes: a step below it is off, a step up from off is 1.
        onChange(g.copy(tickVolGuardK = if (it > 0 && it < 1) (if (g.tickVolGuardK >= 1) 0.0 else 1.0) else it))
    }
}

/** The entry templates as cards with their picture; the chosen one opens its few settings under it. */
@Composable
private fun EntryStep(d: StrategyBuilder.Draft, onChange: (StrategyBuilder.Draft) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    for (t in StrategyBuilder.offered(d.template, d.timeframe, d.markets)) {
        val chosen = t.id == d.template
        Surface(
            Modifier.fillMaxWidth().clickable { if (!chosen) onChange(StrategyBuilder.withTemplate(d, t.id)) }.testTag("template-${t.id}"),
            shape = RoundedCornerShape(Radius.card),
            color = if (chosen) scheme.primary.copy(alpha = 0.10f) else scheme.surface,
            border = BorderStroke(if (chosen) 2.dp else 1.dp, if (chosen) scheme.primary else scheme.outline),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    TemplatePicture(t.picture)
                    Column(Modifier.weight(1f)) {
                        Text((if (chosen) "✓ " else "") + t.title, style = MaterialTheme.typography.titleSmall, color = if (chosen) scheme.primary else scheme.onSurface)
                        Text(t.line, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
                    }
                }
                val value = StrategyBuilder.valueOf(t, d.values)
                if (chosen) for (k in t.knobs) {
                    val lock = StrategyBuilder.switchLock(t.id, k, value)
                    if (k.switch) SwitchLine(k.label, lock ?: k.hint, d.value(k) >= 0.5, enabled = lock == null) { on -> onChange(d.copy(values = d.values + (k.key to if (on) 1.0 else 0.0))) }
                    else if (k.choices.isNotEmpty()) {
                        Text(k.label, style = MaterialTheme.typography.bodyMedium)
                        Segments(k.choices, k.choices.minByOrNull { kotlin.math.abs(it.first - d.value(k)) }?.first) { v -> onChange(d.copy(values = d.values + (k.key to v))) }
                    } else {
                        val step = if (k.decimals > 0) 0.05 else if (k.max > 100) 5.0 else 1.0
                        val (lo, hi) = StrategyBuilder.knobLimits(t.id, k, value)
                        StepperLine(k.label, d.value(k), step, lo, hi, sentence = k.hint.ifEmpty { null }) { v -> onChange(d.copy(values = d.values + (k.key to v))) }
                    }
                }
            }
        }
    }
}

/** Risk per trade for the builder: the four common amounts or your own, changing the draft as you go. */
@Composable
private fun RiskChoice(value: Double, onChange: (Double) -> Unit) {
    var custom by remember { mutableStateOf(value !in RISK_CHOICES) }
    var typed by remember { mutableStateOf(plainNumber(value)) }
    Segments(RISK_CHOICES.map { it as Double? to "${plainNumber(it)}%" } + (null to "Custom"), if (custom) null else value) { v ->
        if (v == null) custom = true else { custom = false; onChange(v) }
    }
    if (custom) {
        OutlinedTextField(typed, { t -> typed = t; t.trim().toDoubleOrNull()?.takeIf { it > 0 && it <= 100 }?.let(onChange) },
            label = { Text("% of equity per trade") }, singleLine = true, isError = typed.trim().toDoubleOrNull()?.let { it > 0 && it <= 100 } != true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
    }
    Hint(if (value <= 1.0) "1% or less is where most traders start." else "▲ Above 1% a run of losses grows fast. Test it first.")
}

/** What stops Next on [step]: only that step's own questions, in the engine's limits. */
internal fun stepProblem(step: BuildStep, d: StrategyBuilder.Draft): String? = when (step) {
    BuildStep.MARKET -> if (d.market.isBlank()) "Choose a market" else if (d.timeframe !in StrategyBuilder.TIMEFRAMES) "Choose a timeframe" else null
    BuildStep.ENTRY -> StrategyBuilder.problem(d.copy(name = d.name.ifBlank { "x" }, confirmations = emptyList(), exits = null, session = null,
        stop = com.golddesk.mobile.data.StopMode("atr", padAtr = null, multiple = 1.5), tpR = 2.0, riskPct = 0.5))
    BuildStep.CONFIRM -> if (d.confirmations.size > StrategyPlan.MAX_CONFIRMATIONS) "At most ${StrategyPlan.MAX_CONFIRMATIONS} confirmations"
        else d.confirmations.firstNotNullOfOrNull { StrategyPlan.problem(it, d.timeframe) } ?: StrategyPlan.flowProblem(d.markets, d.timeframe, d.confirmations)
    BuildStep.STOP -> StrategyBuilder.problem(d.copy(name = d.name.ifBlank { "x" }, confirmations = emptyList(), exits = null, session = null, riskPct = 0.5))
    BuildStep.EXITS -> StrategyPlan.problem(d.exits)
    BuildStep.RISK -> if (d.name.isBlank()) "Give it a name" else StrategyBuilder.problem(d)
    BuildStep.TEST -> StrategyBuilder.problem(d)
}

/** Up to four more triggers under the main one, and how they combine. */
@Composable
private fun MoreTriggers(d: StrategyBuilder.Draft, onChange: (StrategyBuilder.Draft) -> Unit) {
    SectionTitle("More triggers") { WhyLink("Add up to ${StrategyPlan.MAX_TRIGGERS} more. Each is checked on the same candles as the main one.", "More triggers") }
    d.triggers.forEachIndexed { i, tr ->
        val t = StrategyBuilder.template(tr.template)
        WorkspaceCard {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(t?.title ?: tr.template, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                t?.let { WhyLink(it.line, it.title) }
                TextButton(onClick = { onChange(d.copy(triggers = d.triggers.filterIndexed { j, _ -> j != i })) },
                    modifier = Modifier.testTag("trigger-remove-$i")) { Text("Remove") }
            }
            if (t != null) {
                val value = StrategyBuilder.valueOf(t, tr.values)
                for (k in t.knobs.filter { it.key != "with_bias_only" }) {
                    fun put(v: Double) = onChange(d.copy(triggers = d.triggers.mapIndexed { j, x -> if (j == i) x.copy(values = x.values + (k.key to v)) else x }))
                    val lock = StrategyBuilder.switchLock(t.id, k, value)
                    val (lo, hi) = StrategyBuilder.knobLimits(t.id, k, value)
                    if (k.switch) SwitchLine(k.label, lock ?: k.hint, tr.value(k) >= 0.5, enabled = lock == null) { on -> put(if (on) 1.0 else 0.0) }
                    else if (k.choices.isNotEmpty()) {
                        Text(k.label, style = MaterialTheme.typography.bodyMedium)
                        Segments(k.choices, k.choices.minByOrNull { kotlin.math.abs(it.first - tr.value(k)) }?.first) { put(it) }
                    } else StepperLine(k.label, tr.value(k), if (k.decimals > 0) 0.05 else if (k.max > 100) 5.0 else 1.0, lo, hi, sentence = k.hint.ifEmpty { null }) { put(it) }
                }
            }
        }
    }
    if (d.triggers.size < StrategyPlan.MAX_TRIGGERS) {
        var picking by remember { mutableStateOf(false) }
        OutlinedButton(onClick = { picking = !picking }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("trigger-add")) {
            Text(if (picking) "Keep it as it is" else "+ Add a trigger")
        }
        if (picking) for (t in StrategyBuilder.TRIGGER_TEMPLATES.filter { it in StrategyBuilder.offered(null, d.timeframe, d.markets) }) {
            ChoiceTile(title = t.title, detail = t.line, selected = false, onClick = {
                picking = false
                val first = d.triggers.isEmpty()
                onChange(d.copy(triggers = d.triggers + StrategyBuilder.trigger(t.id),
                    withinBars = if (first && d.withinBars == 0) StrategyPlan.DEFAULT_WITHIN_BARS else d.withinBars))
            })
        }
    }
    if (d.triggers.isNotEmpty()) {
        SectionTitle("How they combine")
        Segments(listOf("all" to "All of these", "any" to "Any of these"), d.combine) { onChange(d.copy(combine = it)) }
        if (d.combine == "all") StepperLine("Within", d.withinBars.coerceAtLeast(1).toDouble(), 1.0, 1.0, StrategyPlan.MAX_WITHIN_BARS.toDouble(),
            sentence = "Every trigger fires the same way within this many candles, the last one on the signal candle.", unit = " candles") {
            onChange(d.copy(withinBars = it.toInt()))
        } else Hint("It trades when any one of them fires on a candle.")
    }
}

/** Confirmations: add from the kinds, each with its own settings, or remove. */
@Composable
private fun ConfirmStep(d: StrategyBuilder.Draft, onChange: (StrategyBuilder.Draft) -> Unit) {
    fun put(i: Int, c: com.golddesk.mobile.data.Confirmation) = onChange(d.copy(confirmations = d.confirmations.mapIndexed { j, x -> if (j == i) c else x }))
    val trend = StrategyBuilder.trendOf(d)
    if (trend != null) Hint("Trades only with the ${trend.timeframe} trend (${if (trend.how == StrategyBuilder.Trend.AVERAGES) "averages" else "price structure"}). Change it on the first step, Market and candles.")
    if (d.confirmations.none { !StrategyBuilder.isTrendOf(d, it) }) Hint("No other checks: it trades every signal its triggers give.")
    d.confirmations.forEachIndexed { i, c ->
        if (StrategyBuilder.isTrendOf(d, c)) return@forEachIndexed
        WorkspaceCard {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(StrategyPlan.label(c), style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f).testTag("confirmation-$i"))
                StrategyPlan.KINDS.firstOrNull { it.kind == c.kind }?.let { WhyLink(it.line, StrategyPlan.label(c)) }
                TextButton(onClick = { onChange(d.copy(confirmations = d.confirmations.filterIndexed { j, _ -> j != i })) }) { Text("Remove") }
            }
            val tfs = listOf("" to "This one") + StrategyBuilder.TIMEFRAMES.filter { higherOrSame(it, d.timeframe) }.map { it to it }
            when (c.kind) {
                "ema_trend" -> {
                    StepperLine("Fast average (candles)", (c.fast ?: 20).toDouble(), 1.0, 1.0, 499.0) { put(i, c.copy(fast = it.toInt())) }
                    StepperLine("Slow average (candles)", (c.slow ?: 50).toDouble(), 5.0, 2.0, 500.0) { put(i, c.copy(slow = it.toInt())) }
                    TimeframeChips(tfs, c.timeframe.orEmpty()) { put(i, c.copy(timeframe = it)) }
                }
                "rsi" -> {
                    StepperLine("RSI length (candles)", (c.period ?: 14).toDouble(), 1.0, 2.0, 200.0) { put(i, c.copy(period = it.toInt())) }
                    StepperLine("At least", c.min ?: 50.0, 5.0, 0.0, 100.0) { put(i, c.copy(min = it)) }
                    StepperLine("At most", c.max ?: 80.0, 5.0, 0.0, 100.0) { put(i, c.copy(max = it)) }
                    SwitchLine("Mirror it for sells", "A sell checks 100 minus the band.", c.mirror != false) { put(i, c.copy(mirror = it)) }
                }
                "atr_band" -> {
                    StepperLine("ATR length (candles)", (c.period ?: 14).toDouble(), 1.0, 1.0, 200.0) { put(i, c.copy(period = it.toInt())) }
                    StepperLine("At least (pips)", c.minPips ?: 0.0, 1.0, 0.0, 100_000.0) { put(i, c.copy(minPips = it)) }
                    StepperLine("At most (pips, 0 for no limit)", c.maxPips ?: 0.0, 1.0, 0.0, 100_000.0) { put(i, c.copy(maxPips = it)) }
                }
                "htf_bias" -> TimeframeChips(tfs.drop(1), c.timeframe.orEmpty()) { put(i, c.copy(timeframe = it)) }
                "near_level" -> {
                    for ((k, l) in StrategyPlan.LEVEL_KINDS) ChoiceTile(title = (if (c.levels == k) "✓ " else "") + l, detail = "", selected = c.levels == k, onClick = { put(i, c.copy(levels = k)) })
                    StepperLine("Within (× ATR)", c.maxAtr ?: 0.5, 0.1, 0.1, 20.0) { put(i, c.copy(maxAtr = it)) }
                }
                "away_from_level" -> StepperLine("Room ahead (× ATR)", c.maxAtr ?: 1.0, 0.1, 0.1, 20.0) { put(i, c.copy(maxAtr = it)) }
                "away_from_opposing_fvg" -> {
                    StepperLine("Clear ahead (× ATR)", c.maxAtr ?: 1.5, 0.1, 0.1, 20.0) { put(i, c.copy(maxAtr = it)) }
                    TimeframeChips(tfs, c.timeframe.orEmpty()) { put(i, c.copy(timeframe = it)) }
                }
                "candle" -> Segments(StrategyPlan.PATTERNS, c.pattern) { put(i, c.copy(pattern = it)) }
                "vwap_side" -> Segments(StrategyPlan.ANCHORS, c.anchor ?: "day") { put(i, c.copy(anchor = it)) }
                "flow" -> {
                    StepperLine("Candles to add up", (c.bars ?: 3).toDouble(), 1.0, 1.0, StrategyPlan.maxFlowBars(d.timeframe).toDouble()) { put(i, c.copy(bars = it.toInt())) }
                    Hint(StrategyPlan.flowProblem(d.markets, d.timeframe, listOf(c)) ?: "Reads live Bitcoin order flow. Without it the strategy is switched off and you are told; tests estimate it from volume.")
                }
                "volume" -> {
                    StepperLine("At least (× average)", c.min ?: 1.5, 0.1, 1.0, 10.0) { put(i, c.copy(min = it)) }
                    StepperLine("Average of (candles)", (c.lookback ?: 20).toDouble(), 5.0, 5.0, 200.0) { put(i, c.copy(lookback = it.toInt())) }
                }
                "rsi_divergence" -> {
                    StepperLine("RSI length (candles)", (c.period ?: 14).toDouble(), 1.0, 2.0, 100.0) { put(i, c.copy(period = it.toInt())) }
                    StepperLine("Latest high within (candles)", (c.recent ?: 10).toDouble(), 1.0, 1.0, 100.0) { put(i, c.copy(recent = it.toInt())) }
                    StepperLine("Compared with the (candles) before", (c.lookback ?: 40).toDouble(), 5.0, 10.0, 300.0) { put(i, c.copy(lookback = it.toInt())) }
                }
                "in_order_block" -> {
                    StepperLine("Oldest block (candles)", (c.maxAge ?: 120).toDouble(), 10.0, 5.0, 2000.0) { put(i, c.copy(maxAge = it.toInt())) }
                    StepperLine("Swing size (candles each side)", (c.pivot ?: 2).toDouble(), 1.0, 1.0, 20.0) { put(i, c.copy(pivot = it.toInt())) }
                }
                "when_near" -> {
                    val pickedZones = c.zones.orEmpty()
                    Text("Wait for confirmation only when near:", style = MaterialTheme.typography.labelLarge)
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for ((zk, zl) in StrategyPlan.LEVEL_KINDS) {
                            val on = zk in pickedZones
                            FilterChip(
                                selected = on,
                                onClick = {
                                    val next = if (on) (pickedZones - zk).ifEmpty { listOf(zk) } else pickedZones + zk
                                    put(i, c.copy(zones = next))
                                },
                                label = { Text((if (on) "✓ " else "") + zl) },
                            )
                        }
                    }
                    StepperLine("Zone proximity (× ATR)", c.maxAtr ?: 0.75, 0.1, 0.1, 20.0) { put(i, c.copy(maxAtr = it)) }
                    val req = c.require ?: com.golddesk.mobile.data.Confirmation("candle", pattern = "strong_close")
                    Text("Then require:", style = MaterialTheme.typography.labelLarge)
                    val simpleKinds = listOf("candle", "htf_bias", "ema_trend", "vwap_side", "volume", "in_order_block", "rsi")
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for (sk in simpleKinds) {
                            val title = StrategyPlan.KINDS.firstOrNull { it.kind == sk }?.title ?: sk
                            FilterChip(
                                selected = req.kind == sk,
                                onClick = { put(i, c.copy(require = StrategyPlan.example(sk, d.timeframe))) },
                                label = { Text(title) },
                            )
                        }
                    }
                    when (req.kind) {
                        "candle" -> Segments(StrategyPlan.PATTERNS, req.pattern) { put(i, c.copy(require = req.copy(pattern = it))) }
                        "htf_bias" -> TimeframeChips(tfs.drop(1), req.timeframe.orEmpty()) { put(i, c.copy(require = req.copy(timeframe = it))) }
                        "vwap_side" -> Segments(StrategyPlan.ANCHORS, req.anchor ?: "day") { put(i, c.copy(require = req.copy(anchor = it))) }
                        "volume" -> StepperLine("Volume at least (× avg)", req.min ?: 1.5, 0.1, 1.0, 10.0) { put(i, c.copy(require = req.copy(min = it))) }
                        else -> Hint(StrategyPlan.label(req))
                    }
                }
                "any_of" -> {
                    val subChecks = c.checks.orEmpty()
                    StepperLine("At least this many must agree", (c.minPass ?: 1).toDouble(), 1.0, 1.0, subChecks.size.coerceAtLeast(1).toDouble()) {
                        put(i, c.copy(minPass = it.toInt()))
                    }
                    subChecks.forEachIndexed { subIdx, sub ->
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text("• ${StrategyPlan.label(sub)}", style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                            if (subChecks.size > 2) {
                                TextButton(onClick = {
                                    val next = subChecks.filterIndexed { j, _ -> j != subIdx }
                                    put(i, c.copy(checks = next, minPass = (c.minPass ?: 1).coerceAtMost(next.size)))
                                }) { Text("×") }
                            }
                        }
                    }
                    if (subChecks.size < 6) {
                        val quickOptions = listOf(
                            "Strong close" to com.golddesk.mobile.data.Confirmation("candle", pattern = "strong_close"),
                            "Full engulfing" to com.golddesk.mobile.data.Confirmation("candle", pattern = "full_engulfing"),
                            "Engulfing" to com.golddesk.mobile.data.Confirmation("candle", pattern = "engulfing"),
                            "Pin bar" to com.golddesk.mobile.data.Confirmation("candle", pattern = "pin_bar"),
                            "Inside break" to com.golddesk.mobile.data.Confirmation("candle", pattern = "inside_bar_break"),
                            "VWAP" to com.golddesk.mobile.data.Confirmation("vwap_side", anchor = "day"),
                            "Volume" to com.golddesk.mobile.data.Confirmation("volume", lookback = 20, min = 1.5),
                            "Order block" to com.golddesk.mobile.data.Confirmation("in_order_block", pivot = 2, maxAge = 120),
                        )
                        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            for ((qlbl, qconf) in quickOptions) {
                                FilterChip(
                                    selected = false,
                                    onClick = { put(i, c.copy(checks = subChecks + qconf)) },
                                    label = { Text("+ $qlbl") },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
    if (d.confirmations.size < StrategyPlan.MAX_CONFIRMATIONS) {
        SectionTitle("Add a confirmation")
        val flowOk = StrategyPlan.flowAllowed(d.markets)
        for (k in StrategyPlan.KINDS.filter { it.kind != "flow" || flowOk }) ChoiceTile(title = "+ ${k.title}", detail = k.line, selected = false,
            onClick = { onChange(d.copy(confirmations = d.confirmations + StrategyPlan.example(k.kind, d.timeframe))) },
            modifier = Modifier.testTag("confirm-add-${k.kind}"))
        if (!flowOk) Hint(StrategyPlan.FLOW_BITCOIN_ONLY)
    }
}

private val STRATEGY_TF_SECONDS = mapOf("M1" to 60L, "M5" to 300L, "M15" to 900L, "M30" to 1800L, "H1" to 3600L, "H4" to 14400L, "D1" to 86400L)

/** True when [tf] is [strategyTf] or a longer one it divides into: what a confirmation may use. */
internal fun higherOrSame(tf: String, strategyTf: String): Boolean {
    val t = STRATEGY_TF_SECONDS[tf] ?: return false
    val s = STRATEGY_TF_SECONDS[strategyTf] ?: return false
    return t >= s && t % s == 0L
}

@Composable
private fun TimeframeChips(options: List<Pair<String, String>>, selected: String, onPick: (String) -> Unit) {
    Text("Timeframe", style = MaterialTheme.typography.bodyMedium)
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((v, l) in options) FilterChip(selected = v == selected, onClick = { onPick(v) }, label = { Text((if (v == selected) "✓ " else "") + l) })
    }
}

/**
 * Whose Trade management runs it, then the four exits in R (each off by
 * default with its line) and "Take partials". With the account's picked, its
 * own rows stay as set but greyed out: kept, not used.
 */
@Composable
private fun ExitsStep(d: StrategyBuilder.Draft, accountForAll: Boolean, onChange: (StrategyBuilder.Draft) -> Unit) {
    ManagementChoice(d.management, accountForAll) { onChange(d.copy(management = it)) }
    val live = !accountForAll && d.management != com.golddesk.mobile.data.Strategy.MANAGEMENT_ACCOUNT
    WhyLink(StrategyPlan.EXITS_NOTE, "Exits")
    val x = d.exits
    fun set(next: com.golddesk.mobile.data.StrategyExits?) = onChange(d.copy(exits = next))
    ExitRows(x, live, StrategyBuilder.levelExitBlocked(d)) { set(it) }
    PartialsEditor(x, enabled = live) { set(it) }
    if (x != null) Hint("Test it on recent candles before you turn exits on: they change what the strategy made.")
}

/**
 * Trend candles: which bigger chart decides the direction, how it reads the
 * trend, and a picture of one trend candle holding its entry candles.
 */
@Composable
private fun TrendCandles(d: StrategyBuilder.Draft, onChange: (StrategyBuilder.Draft) -> Unit) {
    val trend = StrategyBuilder.trendOf(d)
    val bigger = StrategyBuilder.trendTimeframes(d.timeframe)
    Text("Trend candles", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 12.dp).testTag("builder-trend"))
    WhyLink("A bigger chart that decides which way it may trade. For example: find entries on M15, trade only the way H4 is going.", "Trend filter")
    if (bigger.isEmpty()) { Hint("Nothing is bigger than ${d.timeframe} here, so it trades both ways."); return }
    val how = trend?.how ?: "off"
    Segments(listOf("off" to "Off", StrategyBuilder.Trend.AVERAGES to "Averages", StrategyBuilder.Trend.STRUCTURE to "Price structure"), how) { want ->
        onChange(StrategyBuilder.withTrend(d, if (want == "off") null else StrategyBuilder.Trend(want, trend?.timeframe ?: StrategyPlan.higherOf(d.timeframe).ifEmpty { bigger.first() })))
    }
    if (trend == null) { Hint("Off: it takes buys and sells, whichever way the bigger chart runs."); return }
    WhyLink(title = "Trend", words = if (trend.how == StrategyBuilder.Trend.AVERAGES) "Up while the 20 average is above the 50 on the trend candles, down while below."
        else "Up while the trend candles make higher highs and lows, down while they make lower ones.")
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for (tf in StrategyBuilder.TIMEFRAMES) {
            val allowed = tf in bigger
            FilterChip(selected = tf == trend.timeframe, enabled = allowed, onClick = { onChange(StrategyBuilder.withTrend(d, trend.copy(timeframe = tf))) },
                label = { Text((if (tf == trend.timeframe) "✓ " else "") + tf) }, modifier = Modifier.testTag("trend-$tf"))
        }
    }
    WhyLink("Only charts bigger than ${d.timeframe} that hold a whole number of its candles.", "Trend chart")
    val n = StrategyBuilder.candlesInside(trend.timeframe, d.timeframe)
    CandleInCandle(n, trend.timeframe, d.timeframe)
    Text("1 ${trend.timeframe} candle = $n ${d.timeframe} candles. It buys only while ${trend.timeframe} is going up, sells only while it is going down.",
        style = MaterialTheme.typography.bodyMedium)
}

/** One trend candle drawn big, with its entry candles climbing inside it. */
@Composable
private fun CandleInCandle(inside: Int, trendTf: String, entryTf: String) {
    val accent = MaterialTheme.colorScheme.primary
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val outline = MaterialTheme.colorScheme.outline
    val shown = inside.coerceIn(1, 24)
    androidx.compose.foundation.Canvas(Modifier.fillMaxWidth().height(120.dp)
        .semantics { contentDescription = "One $trendTf candle holds $inside $entryTf candles" }) {
        val stroke = 1.5.dp.toPx()
        val bodyTop = size.height * 0.14f; val bodyBottom = size.height * 0.86f
        // The trend candle: a wide body from the left edge, its wick above and below.
        val left = 4.dp.toPx(); val right = size.width - 4.dp.toPx(); val mid = (left + right) / 2
        drawLine(accent, androidx.compose.ui.geometry.Offset(mid, 0f), androidx.compose.ui.geometry.Offset(mid, bodyTop), stroke)
        drawLine(accent, androidx.compose.ui.geometry.Offset(mid, bodyBottom), androidx.compose.ui.geometry.Offset(mid, size.height), stroke)
        drawRect(accent, androidx.compose.ui.geometry.Offset(left, bodyTop), androidx.compose.ui.geometry.Size(right - left, bodyBottom - bodyTop),
            style = androidx.compose.ui.graphics.drawscope.Stroke(stroke))
        // Its entry candles, rising from the open (bottom) to the close (top), with small pullbacks.
        val step = (right - left - 12.dp.toPx()) / shown
        val w = step * 0.55f
        for (i in 0 until shown) {
            val x = left + 6.dp.toPx() + step * i + step / 2
            val h = bodyBottom - bodyTop
            val down = i % 4 == 3
            // Each entry candle a real body: centred on its rung of the climb, a pullback every fourth.
            val centre = bodyBottom - h * (0.1f + 0.8f * (i + 0.5f) / shown)
            val half = h * (if (down) 0.05f else 0.09f)
            val top = centre - half; val bot = centre + half
            drawLine(outline, androidx.compose.ui.geometry.Offset(x, top - h * 0.05f), androidx.compose.ui.geometry.Offset(x, bot + h * 0.05f), 1.dp.toPx())
            drawRect(if (down) outline else muted, androidx.compose.ui.geometry.Offset(x - w / 2, top), androidx.compose.ui.geometry.Size(w, (bot - top).coerceAtLeast(2f)))
        }
    }
}
