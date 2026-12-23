package com.golddesk.mobile.ui

import com.golddesk.mobile.data.RunMode

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.TradeReview
import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.LocalStrategies
import com.golddesk.mobile.data.HoursGrid
import com.golddesk.mobile.data.Session
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.style.TextAlign
import com.golddesk.mobile.data.StopMode
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyBuilder
import com.golddesk.mobile.data.StrategyPlan
import com.golddesk.mobile.data.TargetMode
import com.golddesk.mobile.data.WalkForward
import androidx.compose.material3.LinearProgressIndicator
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * One strategy: how it is doing first (status, results, its recent trades
 * with a review on the chart, Test it), then its settings as closed
 * sections that each say their value in one line.
 */
@Composable
internal fun StrategyDetail(
    session: CoreSession,
    row: StrategyLabWords.Row,
    armed: Boolean,
    currency: String,
    label: (String) -> String,
    busy: Boolean,
    contentPadding: PaddingValues,
    onError: (Throwable) -> Unit,
    onMode: (RunMode) -> Unit,
    write: (String?, (CoreSettings) -> CoreSettings) -> Unit,
    onEdit: (StrategyBuilder.Draft) -> Unit,
    onDuplicate: (Strategy) -> Unit,
    onDelete: (String) -> Unit,
    onBack: () -> Unit,
    /** The account runs every strategy on its own Trade management (Settings). */
    accountForAll: Boolean = false,
    /** Every saved strategy, to find this one's session copies or its original. */
    all: List<Strategy> = emptyList(),
    /** Read the saved strategies again, after the engine added some itself (Split by session). */
    onRefresh: () -> Unit = {},
    /** Whether the account's break-even or trailing is on for these markets; null when not known. */
    accountMoves: (List<String>) -> Boolean? = { null },
    /** Optional 1-tap Quick Tune sheet (lets the user switch pairs, risk, session, auto-pause without 7-step wizard). */
    onQuickTune: ((com.golddesk.mobile.data.Strategy) -> Unit)? = null,
) {
    val scope = rememberCoroutineScope()
    val st = row.strategy
    val preset = row.preset
    val status = StrategyLabWords.status(row.on, armed, row.stats, row.mode == RunMode.ALERT)
    var test by remember(row.id) { mutableStateOf<Backtest?>(null) }
    var testing by remember(row.id) { mutableStateOf(false) }
    // The test starts from the connected account's balance when known, else 10,000.
    var money by remember(row.id) { mutableStateOf(com.golddesk.mobile.data.BacktestMoneySettings(com.golddesk.mobile.data.BacktestMoneySettings.startFor(session.state?.balance))) }
    var moneyOk by remember(row.id) { mutableStateOf(true) }
    var walk by remember(row.id) { mutableStateOf<WalkForward?>(null) }
    var walking by remember(row.id) { mutableStateOf(false) }
    var deleting by remember(row.id) { mutableStateOf(false) }
    var open by remember(row.id) { mutableStateOf<String?>(null) }
    var asksSplit by remember(row.id) { mutableStateOf(false) }
    var splitting by remember(row.id) { mutableStateOf(false) }
    var splitNotes by remember(row.id) { mutableStateOf<List<String>?>(null) }
    var group by remember(row.id) { mutableStateOf<com.golddesk.mobile.data.GroupBacktest?>(null) }
    var grouping by remember(row.id) { mutableStateOf(false) }
    val specs = session.state?.specs?.keys.orEmpty()
    val chartBars = engineReviewBars(session.client)

    if (asksSplit && st != null) SplitSheet(row.name, onConfirm = {
        asksSplit = false
        splitting = true
        scope.launch {
            try {
                val done = session.client.splitStrategy(st.id)
                splitNotes = done.notes
                onRefresh()
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(BacktestDepthWords.plainRefusal(e)) } finally { splitting = false }
        }
    }, onDismiss = { asksSplit = false })

    if (deleting) DestructiveConfirmSheet(
        title = StrategyLabWords.removeWords(row).title,
        body = StrategyLabWords.removeWords(row).body,
        confirm = StrategyLabWords.removeWords(row).confirm, onConfirm = { deleting = false; onDelete(row.id) }, onDismiss = { deleting = false },
    )

    Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        TextButton(onClick = onBack, modifier = Modifier.testTag("strategy-back")) { Text("‹ Strategy lab") }
        // State, then the numbers that matter (UX guide, layout rule 4).
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(row.name, style = MaterialTheme.typography.headlineMedium)
                st?.let { BacktestDepthWords.copyLine(it, all) }?.let {
                    Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.testTag("copy-of"))
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(StrategyLabWords.where(row, label), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (row.unproven) NoEdgeBadge()
                }
                Text(status.text, style = MaterialTheme.typography.labelLarge, color = toneColour(status.tone))
            }
        }
        ModeChoice(row.mode, enabled = !busy, tag = "detail-mode", onMode = onMode)
        Hint(row.mode.sentence + " It runs on this phone.")
        if (st != null && onQuickTune != null) {
            OutlinedButton(
                enabled = !busy,
                onClick = { onQuickTune(st) },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) { Text("Change market / Quick Tune") }
        }
        WorkspaceCard {
            val r = row.stats
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                WorkspaceMetric("Open now", if ((r?.open ?: 0) > 0) moneyWords(r!!.floating, currency) else "—", Modifier.weight(1f), if ((r?.open ?: 0) > 0) moneyColour(r!!.floating) else MaterialTheme.colorScheme.onSurface)
                WorkspaceMetric("Closed today", moneyWords(r?.realisedToday ?: 0.0, currency), Modifier.weight(1f), moneyColour(r?.realisedToday ?: 0.0))
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                WorkspaceMetric("Closed, 30 days", moneyWords(r?.realised ?: 0.0, currency), Modifier.weight(1f), moneyColour(r?.realised ?: 0.0))
                WorkspaceMetric("Won, 30 days", StrategyLabWords.record(r) ?: "—", Modifier.weight(1f))
            }
            StrategyLabWords.notice(r)?.let { Hint(it) }
            if (row.on && r?.blocked == StrategyLabWords.LIVE_FLOW_WAITING) Hint(StrategyLabWords.LIVE_FLOW_WAITING)
            else if (row.on && r?.blocked != null && r.blocked != "NoSignalOnClosedBar" && r.blocked != "Unproven")
                Hint("Last skipped a signal: ${StrategyLabWords.humanBlock(r.blocked)}.")
        }

        RecentTrades(session, row.id, currency, onError)

        SectionTitle("Test on recent candles") { WhyLink("Replays it on recent candles. Results are past candles, after costs.", "Test") }
        MoneyControls(money, currency, enabled = !testing) { m, ok -> money = m; moneyOk = ok }
        OutlinedButton(enabled = !testing && st != null && moneyOk, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("detail-test"), onClick = {
            testing = true
            scope.launch {
                try { test = session.client.backtest(row.id, money = money) } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { testing = false }
            }
        }) { Text(if (testing) "Testing…" else if (test != null) "Test again" else "Test it") }
        if (st == null) Hint("Turn it on once, or save its risk, to test it here.")
        test?.let { result ->
            // A copy that keeps only the hours that made money, saved off; built-in strategies keep their own hours.
            val copyHours: ((List<Int>) -> Unit)? = if (preset == null && st != null) { mask ->
                write(BacktestWords.HOURS_SAVED) { cfg -> StrategyBuilder.upsert(cfg, BacktestWords.hoursCopy(st, mask)) }
            } else null
            TestResult(result, digits = session.state?.specs?.get(result.symbol)?.digits ?: 2, onTradeHours = copyHours, loadBars = chartBars, all = all)
        }
        if (BacktestDepthWords.hasGroup(st, all)) {
            SectionTitle(BacktestDepthWords.GROUP_TITLE) { WhyLink(BacktestDepthWords.GROUP_INTRO, "Sessions together") }
            OutlinedButton(enabled = !grouping && moneyOk, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("detail-group-test"), onClick = {
                grouping = true
                scope.launch {
                    try { group = session.client.groupBacktest(row.id, money = money) }
                    catch (e: CancellationException) { throw e } catch (e: Exception) { onError(BacktestDepthWords.plainRefusal(e)) } finally { grouping = false }
                }
            }) { Text(if (grouping) BacktestDepthWords.GROUP_BUSY else BacktestDepthWords.GROUP_TITLE) }
            if (grouping) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Hint("Each copy is replayed on the same candles, so this can take a minute.")
            }
            group?.let { g -> GroupResult(g, all, session.state?.specs?.get(g.combined.symbol)?.digits ?: 2, chartBars) }
        }
        if (st != null) SweepSection(session, st, money, moneyOk, onError = { onError(if (it is Exception) BacktestDepthWords.plainRefusal(it) else it) })

        SectionTitle(WalkForwardWords.BUTTON) { WhyLink(WalkForwardWords.INTRO, "Walk-forward") }
        OutlinedButton(enabled = !walking && st != null, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("detail-walkforward"), onClick = {
            walking = true
            scope.launch {
                try { walk = session.client.walkForward(row.id) } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { walking = false }
            }
        }) { Text(if (walking) WalkForwardWords.BUSY else WalkForwardWords.BUTTON) }
        if (walking) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Hint(WalkForwardWords.PROGRESS)
        }
        walk?.let { w ->
            WorkspaceCard {
                Text((if (w.passed) "● " else "▲ ") + WalkForwardWords.headline(w), style = MaterialTheme.typography.titleMedium,
                    color = toneColour(if (w.passed) StrategyLabWords.Tone.OK else StrategyLabWords.Tone.CAUTION))
                Text(WalkForwardWords.outOfSample(w, currency), style = MaterialTheme.typography.bodyMedium)
                WalkForwardWords.training(w.training, currency).takeIf { it.isNotEmpty() }?.let { Hint(it) }
                WalkForwardWords.why(w)?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                Text(WalkForwardWords.gate(w), style = MaterialTheme.typography.bodyMedium)
            }
        }

        SectionTitle("Settings")
        if (preset != null) {
            val o = StrategyOptions.of(preset, st)
            fun save(next: StrategyOptions, done: String) = write(done) {
                LocalStrategies.setOptions(it, preset, LocalStrategies.brokerSymbol(preset, specs), next.riskPct, next.h1Against)
            }
            Fold("Risk per trade", StrategyLabWords.riskLine(o.riskPct), open == "risk", { open = if (open == "risk") null else "risk" }) {
                RiskPicker(o.riskPct, busy) { save(o.copy(riskPct = it), "Risk saved") }
            }
            Fold("Exits", StrategyLabWords.exitsLine(st, preset), open == "exits", { open = if (open == "exits") null else "exits" }) {
                Hint("The stop and target are the desk's, as tested.")
                SwitchLine("Close when the hourly trend turns", "Once a quarter of the risk is in profit, an hourly close back through the entry closes it.",
                    o.h1Against, enabled = !busy) { save(o.copy(h1Against = it), "Exits saved") }
            }
        } else if (st != null) {
            fun save(done: String, f: (Strategy) -> Strategy) = write(done) { s -> StrategyBuilder.upsert(s, f(s.strategies.firstOrNull { it.id == st.id } ?: st)) }
            Fold("Risk per trade", StrategyLabWords.riskLine(st.riskPct), open == "risk", { open = if (open == "risk") null else "risk" }) {
                RiskPicker(st.riskPct, busy) { v -> save("Risk saved") { it.copy(riskPct = v) } }
            }
            Fold("Stop and target", "${StrategyLabWords.stopWords(st.stop, st.entry)} · ${StrategyLabWords.targetWords(st.tpR, st.target, st.entry)}", open == "exits", { open = if (open == "exits") null else "exits" }) {
                var stop by remember(st.stop) { mutableStateOf(st.stop) }
                var tp by remember(st.tpR) { mutableStateOf(st.tpR) }
                var target by remember(st.target) { mutableStateOf(st.target) }
                var entry by remember(st.entry) { mutableStateOf(st.entry) }
                val ownRange = when (entry.kind) { "failed_break" -> entry.aim != "mid"; "level_cluster" -> entry.aim != "next_line"; else -> null }
                StopTargetEditor(stop, tp, { stop = it }, { tp = it }, target, range = ownRange, cluster = entry.kind == "level_cluster",
                    ownAim = if (entry.kind == "vwap" && entry.mode == "fade") "VWAP" else if (entry.kind == "double_pattern") (if (entry.way == "second_top") "the middle line" else "the pattern's height") else null,
                    onRange = { far -> entry = entry.copy(aim = when (entry.kind) {
                        "level_cluster" -> if (far) "next_cluster" else "next_line"
                        else -> if (far) "opposite" else "mid" }) }) { target = it }
                val issue = (if (stop.structural) StrategyBuilder.structuralProblem(stop) else null) ?: StrategyBuilder.targetProblem(target)
                issue?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
                BottomPrimary("Save stop and target", enabled = !busy && issue == null && (stop != st.stop || tp != st.tpR || target != st.target || entry != st.entry)) {
                    save("Stop and target saved") { it.copy(stop = stop, tpR = tp, target = target, entry = entry) }
                }
            }
            val accountRuns = accountForAll || st.usesAccountManagement
            val accountStops = StrategyPlan.accountRunsStops(st, accountForAll)
            Fold(StrategyPlan.MANAGEMENT_TITLE, StrategyPlan.exitsLine(st.exits, accountStops, accountMoves(st.symbols)),
                open == "management", { open = if (open == "management") null else "management" }) {
                ManagementChoice(st.management, accountForAll, enabled = !busy) { pick ->
                    save(if (pick == null) "Using this strategy's own Trade management" else "Using the account's Trade management") { it.copy(management = pick) }
                }
                if (accountStops && accountMoves(st.symbols) == false) Hint(StrategyPlan.ACCOUNT_STOPS_OFF_HINT)
                WhyLink(StrategyPlan.EXITS_NOTE, "Exits")
                var exits by remember(st.exits) { mutableStateOf(st.exits) }
                ExitRows(exits, live = !busy && !accountRuns, levelBlocked = StrategyBuilder.fromStrategy(st)?.let { StrategyBuilder.levelExitBlocked(it) }) { exits = it }
                PartialsEditor(exits, enabled = !busy && !accountRuns) { exits = it }
                val issue = StrategyPlan.problem(exits)
                issue?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
                BottomPrimary("Save exits", enabled = !busy && !accountRuns && issue == null && exits != st.exits) {
                    save("Exits saved") { it.copy(exits = exits) }
                }
                if (accountRuns) Hint("Its own exits are kept for when you switch back.")
                else if (exits != st.exits) Hint("Test it on recent candles before you save: exits change what the strategy made.")
            }
            Fold("When it may act", StrategyLabWords.hoursLine(st.session), open == "hours", { open = if (open == "hours") null else "hours" }) {
                var ses by remember(st.session) { mutableStateOf(st.session) }
                HoursEditor(ses, weekends = st.symbols.any { StrategyBuilder.tradesWeekends(it) },
                    serverOffsetMinutes = ((session.state?.serverUtcOffsetSeconds ?: 0L) / 60).toInt()) { ses = it }
                BottomPrimary("Save hours", enabled = !busy && ses != st.session) { save("Hours saved") { it.copy(session = ses) } }
            }
            Fold("Limits", StrategyLabWords.limitsLine(st, currency), open == "limits", { open = if (open == "limits") null else "limits" }) {
                var max by remember(st.maxPositions) { mutableStateOf(st.maxPositions.toDouble()) }
                var wait by remember(st.cooldownBars) { mutableStateOf(st.cooldownBars.toDouble()) }
                var loss by remember(st.dailyLossStop) { mutableStateOf(st.dailyLossStop) }
                StepperLine("Trades open at once", max, 1.0, 1.0, 20.0) { max = it }
                StepperLine("Candles to wait after a trade", wait, 1.0, 0.0, 500.0) { wait = it }
                StepperLine("Stop for the day after losing", loss, 10.0, 0.0, 1_000_000.0, sentence = "Account cash; 0 is no limit.", unit = " $currency".trimEnd()) { loss = it }
                val changed = max.toInt() != st.maxPositions || wait.toInt() != st.cooldownBars || loss != st.dailyLossStop
                BottomPrimary("Save limits", enabled = !busy && changed) { save("Limits saved") { it.copy(maxPositions = max.toInt(), cooldownBars = wait.toInt(), dailyLossStop = loss) } }
            }
            val draft = StrategyBuilder.fromStrategy(st)
            Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (draft != null) ActionButton("Edit", Modifier.weight(1f), enabled = !busy) { onEdit(draft) }
                if (draft != null) ActionButton("Duplicate", Modifier.weight(1f), enabled = !busy) { onDuplicate(st) }
                ActionButton(StrategyLabWords.removeWords(row).action, Modifier.weight(1f), enabled = !busy, danger = true) { deleting = true }
            }
            if (draft == null) Hint("This strategy's entry is not one of the builder's, so it keeps its own settings.")
            if (BacktestDepthWords.canSplit(st, builtIn = false, all = all)) {
                ActionButton(if (splitting) BacktestDepthWords.SPLIT_BUSY else BacktestDepthWords.SPLIT_TITLE, Modifier.fillMaxWidth(),
                    enabled = !busy && !splitting, tag = "detail-split") { asksSplit = true }
                Hint("One copy for each session it trades in, listed under it, each off until you turn it on.")
            }
            splitNotes?.let { notes ->
                WorkspaceCard {
                    Text("Split by session", style = MaterialTheme.typography.titleSmall)
                    Text("Its session copies are saved under it in the list, each off.", style = MaterialTheme.typography.bodyMedium)
                    for (n in notes) Text(n, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

/** A closed settings section: its title and current value in one line; tap to open its controls. */
@Composable
internal fun Fold(title: String, value: String, open: Boolean, onToggle: () -> Unit, content: @Composable () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    OpenForSetting(title, open, onToggle)
    Surface(shape = RoundedCornerShape(Radius.card), color = scheme.surface, border = BorderStroke(1.dp, scheme.outline), modifier = Modifier.fillMaxWidth()) {
        Column {
            Row(Modifier.fillMaxWidth().settingSpot(title).clickable(onClick = onToggle).heightIn(min = MinTap).padding(horizontal = 16.dp, vertical = 10.dp).testTag("fold-$title"),
                verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(title, style = MaterialTheme.typography.titleSmall)
                    Text(value, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
                }
                Text(if (open) "⌃" else "⌄", style = MaterialTheme.typography.titleMedium, color = scheme.primary)
            }
            AnimatedVisibility(open) {
                Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { content() }
            }
        }
    }
}

internal val RISK_CHOICES = listOf(0.5, 1.0, 2.0, 5.0)

/** Risk per trade: 0.5, 1, 2 or 5%, or Custom; [onSave] gets the new value. */
@Composable
internal fun RiskPicker(value: Double, busy: Boolean, saveLabel: String = "Save risk", onSave: (Double) -> Unit) {
    var custom by remember(value) { mutableStateOf(value !in RISK_CHOICES) }
    var typed by remember(value) { mutableStateOf(plainNumber(value)) }
    Segments(RISK_CHOICES.map { it as Double? to "${plainNumber(it)}%" } + (null to "Custom"), if (custom) null else value, !busy) { v ->
        if (v == null) custom = true else { custom = false; if (v != value) onSave(v) }
    }
    if (custom) {
        val v = typed.trim().toDoubleOrNull()
        val ok = v != null && v > 0 && v <= 100
        OutlinedTextField(typed, { typed = it }, label = { Text("% of equity per trade") }, singleLine = true, isError = !ok,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
        if (!ok) Hint("More than 0% and at most 100% of equity.")
        BottomPrimary(saveLabel, enabled = ok && !busy && v != value) { onSave(v!!) }
    }
}

/** Where the stop goes and how far the target is, with the picture that follows them. */
@Composable
internal fun StopTargetEditor(
    stop: StopMode, tpR: Double, onStop: (StopMode) -> Unit, onTarget: (Double) -> Unit,
    target: TargetMode? = null,
    /** An entry with its own target: a failed break (true: the other end of the range, false: its middle) or a
     *  level cluster ([cluster]; true: the next cluster, false: the next line). Null for every other entry. */
    range: Boolean? = null, onRange: (Boolean) -> Unit = {},
    cluster: Boolean = false,
    /** What a 0R target aims at by itself ("VWAP" for a VWAP fade); null: it needs a target. */
    ownAim: String? = null,
    onTargetMode: (TargetMode?) -> Unit = {},
) {
    for ((m, title, line) in STOP_CHOICES) {
        val chosen = stop.mode == m
        ChoiceTile(title = (if (chosen) "✓ " else "") + title, detail = line, selected = chosen, onClick = {
            if (!chosen) onStop(when (m) {
                "atr" -> StopMode("atr", padAtr = null, multiple = 1.5)
                "pips" -> StopMode("pips", padAtr = null, pips = 20.0)
                "last_swing" -> StopMode("last_swing", padAtr = 0.25)
                else -> StopMode.structural(m)
            })
        }, modifier = Modifier.testTag("stop-$m"))
    }
    when (stop.mode) {
        "atr" -> StepperLine("Stop distance", stop.multiple ?: 1.5, 0.25, 0.25, 10.0, sentence = "Times the average candle range (ATR).", unit = "×") { onStop(stop.copy(multiple = it)) }
        "pips" -> StepperLine("Stop distance", stop.pips ?: 20.0, 5.0, 1.0, 100_000.0, unit = " pips") { onStop(stop.copy(pips = it)) }
        "swing", "level", "structure_break" -> {
            StepperLine("Room past it", stop.padAtr ?: 0.1, 0.05, 0.0, 5.0, sentence = "Times ATR beyond the swing or level.", unit = "×") { onStop(stop.copy(padAtr = it)) }
            if (stop.mode == "level") {
                Text("Levels it may use", style = MaterialTheme.typography.bodyMedium)
                LevelKindChips(stop.kinds ?: listOf("sr", "period", "session")) { onStop(stop.copy(kinds = it)) }
            } else StepperLine("Look back", (stop.lookback ?: if (stop.mode == "swing") 48 else 120).toDouble(), 6.0, 6.0, 1000.0, unit = " candles") { onStop(stop.copy(lookback = it.toInt())) }
            StepperLine("Nearest allowed", stop.minStopAtr ?: 0.25, 0.25, 0.0, 49.0, unit = "× ATR") { onStop(stop.copy(minStopAtr = it)) }
            StepperLine("Furthest allowed", stop.maxStopAtr ?: 6.0, 0.5, 0.5, 50.0, unit = "× ATR",
                sentence = "A stop nearer or further than this skips the trade; it never falls back to an ATR stop.") { onStop(stop.copy(maxStopAtr = it)) }
        }
        else -> StepperLine("Room past the swing", stop.padAtr ?: 0.25, 0.05, 0.0, 5.0, sentence = "Times ATR beyond the last swing high or low.", unit = "×") { onStop(stop.copy(padAtr = it)) }
    }
    SectionTitle("Target")
    val nextLevel = target?.mode == "next_level"
    if (range != null) {
        // A failed break aims back into the range it failed from, unless a target is set.
        val now = when { target == null -> "range"; nextLevel -> "level"; else -> "r" }
        Segments(listOf("range" to (if (cluster) "Its own levels" else "Into the range"), "r" to "R multiple", "level" to "Next level"), now) { want ->
            if (want != now) onTargetMode(when (want) { "range" -> null; "level" -> TargetMode.nextLevel(); else -> TargetMode("r_multiple", r = 2.0) })
        }
        if (target == null) {
            if (cluster) {
                Segments(listOf(true to "Next cluster", false to "Next line"), range) { onRange(it) }
                WhyLink(title = "Target", words = if (range) "Targets the nearest cluster the other way, at least the risk away; with none, the next line."
                    else "Targets the nearest single line the other way, at least the risk away.")
            } else {
                Segments(listOf(true to "Other end", false to "Middle (50%)"), range) { onRange(it) }
                WhyLink(title = "Target", words = if (range) "Targets the far side of the range the break failed from." else "Targets the middle of the range the break failed from.")
            }
            StopTargetPicture(StrategyLabWords.stopWords(stop), 0.0, ownAim = if (cluster) (if (range) "Next cluster" else "Next line") else if (range) "Other end" else "Middle")
            return
        }
    } else Segments(listOf(false to "R multiple", true to "Next level"), nextLevel) { want ->
        if (want != nextLevel) onTargetMode(if (want) TargetMode.nextLevel() else null)
    }
    if (nextLevel && target != null) {
        StepperLine("At least", target.minR ?: 1.0, 0.25, 0.0, 20.0, unit = "R away", sentence = "Just short of the first level at least this far away, the way of the trade.") { onTargetMode(target.copy(minR = it)) }
        StepperLine("Short of it by", target.bufferAtr ?: 0.1, 0.05, 0.0, 5.0, unit = "× ATR") { onTargetMode(target.copy(bufferAtr = it)) }
        Text("Levels it may use", style = MaterialTheme.typography.bodyMedium)
        LevelKindChips(target.kinds ?: listOf("sr", "period", "session", "swing")) { onTargetMode(target.copy(kinds = it)) }
        StepperLine("With no level", target.fallbackR ?: 0.0, 0.5, 0.0, 20.0, unit = "R",
            sentence = "0 skips the trade; more places the target this many times the risk instead.") { onTargetMode(target.copy(fallbackR = it)) }
    } else if (target?.mode == "r_multiple") {
        StepperLine("Target", target.r ?: 2.0, 0.5, 0.5, 20.0, sentence = "Times the risk.", unit = "R") { onTargetMode(target.copy(r = it)) }
    } else StepperLine("Target", tpR, 0.5, if (ownAim != null) 0.0 else 0.5, 20.0, sentence = if (ownAim != null) "Times the risk; 0 aims at $ownAim." else "Times the risk.", unit = "R") { onTarget(it) }
    if (stop.structural || nextLevel) WhyLink(STRUCTURE_NOTE, "Levels")
    StopTargetPicture(StrategyLabWords.stopWords(stop), if (target?.mode == "r_multiple") target.r ?: tpR else tpR,
        ownAim = ownAim.takeIf { target == null && tpR <= 0 })
}

/** The stop choices, in the builder's words. */
internal val STOP_CHOICES = listOf(
    Triple("atr", "ATR distance", "A set number of average candle ranges from the entry."),
    Triple("pips", "Fixed pips", "The same distance every time."),
    Triple("last_swing", "Behind the signal candle", "Past the signal candle's high or low, with a little room."),
    Triple("swing", "Beyond the last swing", "Past the latest swing low for a buy, swing high for a sell."),
    Triple("level", "Beyond the nearest level", "Past the nearest support, resistance or day, week or month level."),
    Triple("structure_break", "Beyond the swing before the break", "Past the swing whose break would turn the trend."),
)

internal const val STRUCTURE_NOTE = "Stops and targets at structure are trusted after entry: no break-even or trailing moves them unless you set them in Exits."

private val LEVEL_KINDS = listOf("sr" to "Support and resistance", "period" to "Day, week, month", "session" to "Sessions", "swing" to "Swings", "fvg" to "Gaps")

@Composable
private fun LevelKindChips(selected: List<String>, onChange: (List<String>) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((k, l) in LEVEL_KINDS) {
            val on = k in selected
            FilterChip(selected = on, onClick = { onChange(if (on) selected - k else selected + k) }, label = { Text((if (on) "✓ " else "") + l) })
        }
    }
}

/** The hours (broker clock) and days a strategy may open a trade. */
@Composable
internal fun HoursEditor(s: Session, weekends: Boolean = false, serverOffsetMinutes: Int = 0, onChange: (Session) -> Unit) {
    val showWeekend = HoursGrid.showsWeekend(s, weekends)
    val mask = HoursGrid.mask(s, serverOffsetMinutes)
    var refused by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Tap or drag to paint the hours it may trade, in UK time.", style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        WhyLink("Each square is a block of the UK day, summer time included. The strategy only opens trades in the blocks that are on. " +
            "London opens at 08:00 and New York at 14:30, UK time.", "Trading hours")
    }
    if (s.ukHours == null && s.startMinute != s.endMinute)
        Hint("Saved now: ${StrategyLabWords.hoursLine(s)}. Painting replaces it.")
    HoursGridView(mask, rows = if (showWeekend) 7 else 5) { day, block, on ->
        val next = HoursGrid.set(s, mask, day, block, on)
        refused = next == null
        next?.let(onChange)
    }
    if (refused) Text("▲ At least one block stays on.", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
    TextButton(onClick = { refused = false; onChange(HoursGrid.everyHour(s, showWeekend)) }, modifier = Modifier.testTag("hours-every")) { Text("Every hour") }
}

/**
 * The week grid itself: a row per day, a column per block, the London and
 * New York opens marked over their columns. One gesture paints: the first
 * square touched decides on or off, and every square the finger crosses
 * takes that value; a tap is a gesture that never moves.
 */
@Composable
internal fun HoursGridView(mask: List<Int>, rows: Int, onPaint: (day: Int, block: Int, on: Boolean) -> Unit) {
    val cols = HoursGrid.BLOCKS.size
    val rowHeight = 40.dp
    val labelWidth = 40.dp
    val currentMask by rememberUpdatedState(mask)
    val paint by rememberUpdatedState(onPaint)
    val onColour = MaterialTheme.colorScheme.primary
    val offColour = MaterialTheme.colorScheme.surfaceVariant
    val openColour = MaterialTheme.colorScheme.tertiary
    Column(Modifier.fillMaxWidth().testTag("hours-grid")) {
        // The opens, over their columns.
        Row(Modifier.fillMaxWidth()) {
            Spacer(Modifier.width(labelWidth))
            for (b in 0 until cols) {
                val opens = HoursGrid.OPENS.filter { it.block == b }
                Text(opens.joinToString("\n") { "${it.name} ${it.time}" }, style = MaterialTheme.typography.labelSmall, color = openColour,
                    textAlign = TextAlign.Center, maxLines = 2, modifier = Modifier.weight(1f))
            }
        }
        Row(Modifier.fillMaxWidth()) {
            Spacer(Modifier.width(labelWidth))
            for (b in HoursGrid.BLOCKS) Text(b.label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center, softWrap = false, modifier = Modifier.weight(1f))
        }
        Row(Modifier.fillMaxWidth()) {
            Column(Modifier.width(labelWidth)) {
                for (d in 0 until rows) Box(Modifier.height(rowHeight), contentAlignment = Alignment.CenterStart) {
                    Text(HoursGrid.DAYS[d], style = MaterialTheme.typography.labelMedium)
                }
            }
            Canvas(
                Modifier.weight(1f).height(rowHeight * rows).testTag("hours-cells").pointerInput(rows) {
                    fun cell(p: Offset): Pair<Int, Int>? {
                        if (p.x < 0 || p.y < 0 || p.x >= size.width || p.y >= size.height) return null
                        return (p.y / (size.height / rows.toFloat())).toInt().coerceIn(0, rows - 1) to
                            (p.x / (size.width / cols.toFloat())).toInt().coerceIn(0, cols - 1)
                    }
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val first = cell(down.position) ?: return@awaitEachGesture
                        down.consume()
                        val on = !HoursGrid.isOn(currentMask, first.first, first.second)
                        var last = first
                        paint(first.first, first.second, on)
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) break
                            change.consume()
                            val c = cell(change.position) ?: continue
                            if (c != last) { last = c; paint(c.first, c.second, on) }
                        }
                    }
                },
            ) {
                val cw = size.width / cols
                val rh = size.height / rows
                val gap = 2.dp.toPx()
                for (d in 0 until rows) for (b in 0 until cols) {
                    drawRoundRect(
                        if (HoursGrid.isOn(mask, d, b)) onColour else offColour,
                        topLeft = Offset(b * cw + gap, d * rh + gap),
                        size = Size(cw - 2 * gap, rh - 2 * gap),
                        cornerRadius = CornerRadius(4.dp.toPx()),
                    )
                }
                // A line at each open, at its minute within its block.
                for (o in HoursGrid.OPENS) {
                    val blk = HoursGrid.BLOCKS[o.block]
                    val x = o.block * cw + cw * (o.minute - blk.start) / (blk.end - blk.start).toFloat()
                    drawLine(openColour, Offset(x, 0f), Offset(x, size.height), strokeWidth = 2.dp.toPx())
                }
            }
        }
    }
}

/**
 * The strategy's own closed trades from the last 30 days (their opening deal
 * carries `st:<id>`, as gd-core stamps it), each with its review on the chart.
 */
@Composable
private fun RecentTrades(session: CoreSession, id: String, currency: String, onError: (Throwable) -> Unit) {
    var trades by remember(id) { mutableStateOf<List<Trade>?>(null) }
    var reviewing by remember(id) { mutableStateOf<Trade?>(null) }
    LaunchedEffect(session, id) {
        val now = System.currentTimeMillis() / 1000
        trades = try {
            aggregateTrades(session.client.deals(now - 30 * 86_400, now + 60))
                .filter { it.openComment.substringBefore('#').trim() == "st:$id" }
                .sortedByDescending { it.closeTime }.take(5)
        } catch (e: CancellationException) { throw e } catch (_: Exception) { emptyList() }
    }
    reviewing?.let { t ->
        val review = remember(t) { TradeReview.fromDeals(t.deals, null)?.copy(currency = session.state?.currency.orEmpty()) }
        if (review != null) TradeReviewDialog(review = review, title = "Review #${t.positionId}", digits = session.state?.specs?.get(t.symbol)?.digits ?: 2,
            loadBars = engineReviewBars(session.client), onClose = { reviewing = null })
    }
    SectionTitle("Recent trades")
    val list = trades
    when {
        list == null -> Hint("Loading its trades…")
        list.isEmpty() -> Hint("Its closed trades from the last 30 days show here, each with a review on the chart.")
        else -> {
            val fmt = remember { SimpleDateFormat("d MMM HH:mm", Locale.UK) }
            for (t in list) Row(Modifier.fillMaxWidth().clickable { reviewing = t }.heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
                val buy = t.side.equals("buy", ignoreCase = true)
                Column(Modifier.weight(1f)) {
                    Text("${if (buy) "▲ Buy" else "▼ Sell"} · ${fmt.format(Date(t.closeTime * 1000))}", style = MaterialTheme.typography.bodyMedium)
                    Text("Review on the chart ›", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
                Text(moneyWords(t.net, currency), style = MaterialTheme.typography.titleSmall, color = moneyColour(t.net))
            }
        }
    }
}
