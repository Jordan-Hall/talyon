package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.BacktestMoneySettings
import com.golddesk.mobile.data.BacktestTrade
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.GroupBacktest
import com.golddesk.mobile.data.Robustness
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.Sweep
import com.golddesk.mobile.data.SweepChoice
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/*
 * The deeper backtest pieces on a strategy's page: the Split by session
 * sheet, How far to trust it, the session copies tested together, Try a
 * range of settings, and a tested trade on the chart. The words are in
 * BacktestDepthWords.
 */

/** Before Split by session: what it makes, then "Split by session" or "Keep it as it is". Nothing trades from it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SplitSheet(name: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text("Split $name by session?", style = MaterialTheme.typography.headlineMedium)
            Text(BacktestDepthWords.SPLIT_BODY, style = MaterialTheme.typography.bodyMedium)
            Button(onClick = onConfirm, shape = RoundedCornerShape(Radius.control),
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("split-confirm")) { Text(BacktestDepthWords.SPLIT_TITLE) }
            TextButton(onClick = onDismiss, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(BacktestDepthWords.SPLIT_KEEP) }
        }
    }
}

/** How far to trust it: whether it would pass the quality check, then one line per finding. */
@Composable
internal fun RobustnessCard(r: Robustness) {
    WorkspaceCard {
        Text(BacktestDepthWords.TRUST_TITLE, style = MaterialTheme.typography.titleSmall, modifier = Modifier.testTag("backtest-trust"))
        Text((if (r.passesGate) "● " else "▲ ") + BacktestDepthWords.gateLine(r), style = MaterialTheme.typography.titleMedium,
            color = toneColour(if (r.passesGate) StrategyLabWords.Tone.OK else StrategyLabWords.Tone.CAUTION))
        for (w in r.words) Text(w, style = MaterialTheme.typography.bodyMedium)
    }
}

/** The session copies tested together: the combined result as any test, then the limit and one line per copy. */
@Composable
internal fun GroupResult(g: GroupBacktest, all: List<Strategy>, digits: Int, loadBars: ReviewBarLoader?) {
    WorkspaceCard {
        Text("Each session", style = MaterialTheme.typography.titleSmall, modifier = Modifier.testTag("group-parts"))
        Text(BacktestDepthWords.peakLine(g), style = MaterialTheme.typography.bodyMedium)
        for (part in g.parts) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(BacktestDepthWords.partLine(part, all), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        }
        Hint("Below: every copy's trades as one account.")
    }
    TestResult(g.combined, digits = digits, loadBars = loadBars, all = all)
}

/** A tested trade on the chart: the words first, then the review with its entry, stop, target and exit marked. */
@Composable
internal fun TestTradeDialog(t: BacktestTrade, b: Backtest, digits: Int, all: List<Strategy>, loadBars: ReviewBarLoader?, onClose: () -> Unit) {
    val review = remember(t) { BacktestDepthWords.tradeReview(t, b.symbol).copy(currency = b.money.currency) }
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.fillMaxSize()) {
                Text(BacktestDepthWords.tradeWords(t, digits), style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s).testTag("test-trade-words"))
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    TradeReviewContent(review, title = BacktestDepthWords.tradeTitle(t, all), digits = digits, loadBars = loadBars, onClose = onClose,
                        initialTimeframe = BacktestDepthWords.reviewTimeframe(b.timeframe))
                }
            }
        }
    }
}

/**
 * Try a range of settings: the settings the grid can vary load when asked;
 * pick two (the first two to start), then every pair is replayed and shown
 * as a grid of total R with the best marked.
 */
@Composable
internal fun SweepSection(session: CoreSession, st: Strategy, money: BacktestMoneySettings, moneyOk: Boolean, onError: (Throwable) -> Unit) {
    val scope = rememberCoroutineScope()
    var choices by remember(st.id) { mutableStateOf<List<SweepChoice>?>(null) }
    var loading by remember(st.id) { mutableStateOf(false) }
    var across by remember(st.id) { mutableStateOf(0) }
    var down by remember(st.id) { mutableStateOf(1) }
    var result by remember(st.id) { mutableStateOf<Sweep?>(null) }
    var running by remember(st.id) { mutableStateOf(false) }

    SectionTitle(BacktestDepthWords.SWEEP_TITLE) { WhyLink(BacktestDepthWords.SWEEP_INTRO, "Settings grid") }
    val list = choices
    if (list == null) {
        OutlinedButton(enabled = !loading, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("sweep-open"), onClick = {
            loading = true
            scope.launch {
                try {
                    val got = session.client.sweepChoices(st)
                    BacktestDepthWords.defaultPair(got)?.let { (x, y) -> across = x; down = y }
                    choices = got
                } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { loading = false }
            }
        }) { Text(if (loading) "Loading the settings…" else "Choose two settings") }
        return
    }
    if (list.size < 2) { Hint(BacktestDepthWords.SWEEP_TOO_FEW); return }

    Text("Across", style = MaterialTheme.typography.labelLarge)
    SweepPicker(list, across, enabled = !running) { across = it }
    Text("Down", style = MaterialTheme.typography.labelLarge)
    SweepPicker(list, down, enabled = !running) { down = it }
    val x = list.getOrNull(across)
    val y = list.getOrNull(down)
    val ok = BacktestDepthWords.pairOk(x, y)
    if (x != null && y != null && x.key == y.key) Text("▲ Choose two different settings.", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
    OutlinedButton(enabled = !running && ok && moneyOk, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("sweep-run"), onClick = {
        if (x == null || y == null) return@OutlinedButton
        running = true
        scope.launch {
            try { result = session.client.sweep(st, "", BacktestDepthWords.axis(x), BacktestDepthWords.axis(y), money = money) }
            catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { running = false }
        }
    }) { Text(if (running) BacktestDepthWords.SWEEP_BUSY else if (result != null) "Try them again" else "Try them") }
    if (running) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        Hint(BacktestDepthWords.SWEEP_PROGRESS)
    }
    result?.let { SweepGrid(it) }
}

/** One chip per setting the grid can try; the chosen one ticked. */
@Composable
private fun SweepPicker(choices: List<SweepChoice>, selected: Int, enabled: Boolean, onPick: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        choices.forEachIndexed { i, c ->
            val on = i == selected
            FilterChip(selected = on, enabled = enabled, onClick = { onPick(i) }, label = { Text((if (on) "✓ " else "") + c.label) })
        }
    }
}

/** The grid: total R for each pair, the down setting's values on the left, the across setting's on top. Tap any cell to inspect. */
@Composable
internal fun SweepGrid(s: Sweep, onApplyPair: ((String, Double, String, Double) -> Unit)? = null) {
    val scheme = MaterialTheme.colorScheme
    val labelWidth = 56.dp
    var picked by remember(s) { mutableStateOf<com.golddesk.mobile.data.SweepCell?>(null) }
    WorkspaceCard {
        Text("Total R for each pair", style = MaterialTheme.typography.titleSmall, modifier = Modifier.testTag("sweep-grid"))
        Hint("${s.yLabel} down, ${s.xLabel} across. ${s.symbol} ${s.timeframe}, after costs, ${BacktestWords.quality(Backtest(dataQuality = s.dataQuality)).lowercase()}. Tap any cell to inspect.")
        Row(Modifier.fillMaxWidth()) {
            Box(Modifier.width(labelWidth))
            for (xv in s.x.values) Text(BacktestDepthWords.axisValue(xv), style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant,
                textAlign = TextAlign.Center, modifier = Modifier.weight(1f))
        }
        s.y.values.forEachIndexed { row, yv ->
            Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(BacktestDepthWords.axisValue(yv), style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant, modifier = Modifier.width(labelWidth))
                for (col in s.x.values.indices) {
                    val c = BacktestDepthWords.cellAt(s, row, col)
                    val best = BacktestDepthWords.isBest(s, row, col)
                    val isPicked = picked != null && c != null && picked == c
                    val tried = c != null && c.invalid == null
                    val total = if (c != null && tried) c.totalR else 0.0
                    val fill = when {
                        !tried -> scheme.surfaceVariant
                        total > 0 -> ProfitGreen.copy(alpha = 0.18f)
                        total < 0 -> LossRed.copy(alpha = 0.18f)
                        else -> scheme.surfaceVariant
                    }
                    val shape = RoundedCornerShape(4.dp)
                    val text = BacktestDepthWords.cellText(c)
                    Box(
                        Modifier.weight(1f).padding(horizontal = 2.dp).heightIn(min = MinTap).clip(shape).background(fill)
                            .clickable(enabled = c != null) { picked = c }
                            .then(
                                when {
                                    isPicked -> Modifier.border(BorderStroke(2.dp, scheme.tertiary), shape)
                                    best -> Modifier.border(BorderStroke(2.dp, scheme.primary), shape)
                                    else -> Modifier
                                }
                            )
                            .semantics { contentDescription = "${s.yLabel} ${BacktestDepthWords.axisValue(yv)}, ${s.xLabel} ${BacktestDepthWords.axisValue(c?.x ?: 0.0)}: " +
                                (if (tried) "$text R" else (c?.invalid ?: "not tried")) + (if (best) ", the best" else "") },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text((if (best) "✓ " else "") + text, style = MaterialTheme.typography.labelMedium,
                            color = if (tried) moneyColour(total) else scheme.onSurfaceVariant, maxLines = 1)
                    }
                }
            }
        }
        BacktestDepthWords.bestLine(s)?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
        picked?.let { cell ->
            Surface(
                Modifier.fillMaxWidth().padding(top = 6.dp),
                shape = RoundedCornerShape(Radius.control),
                color = scheme.surfaceVariant.copy(alpha = 0.55f),
            ) {
                Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("${s.xLabel} = ${BacktestDepthWords.axisValue(cell.x)}  ·  ${s.yLabel} = ${BacktestDepthWords.axisValue(cell.y)}", style = MaterialTheme.typography.titleSmall)
                    if (cell.invalid != null) {
                        Text(cell.invalid, style = MaterialTheme.typography.bodySmall, color = WarnAmber)
                    } else {
                        Text("Total ${String.format(java.util.Locale.UK, "%+.1f", cell.totalR)} R · ${cell.trades} trades", style = MaterialTheme.typography.bodySmall)
                        if (onApplyPair != null) {
                            OutlinedButton(
                                onClick = { onApplyPair(s.x.key, cell.x, s.y.key, cell.y) },
                                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                            ) { Text("Apply these settings") }
                        }
                    }
                }
            }
        }
        if (s.cells.any { it.invalid != null }) Hint("A dash is a pair this strategy cannot take.")
        for (w in s.words) Text(w, style = MaterialTheme.typography.bodyMedium)
    }
}
