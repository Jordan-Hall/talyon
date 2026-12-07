package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.BarReplaySession
import com.golddesk.mobile.chart.BracketDraft
import com.golddesk.mobile.chart.ChartBracketPlanner
import com.golddesk.mobile.chart.RadarSeverity
import com.golddesk.mobile.chart.RadarSignal
import com.golddesk.mobile.data.*
import java.util.Locale
import kotlin.math.abs

/**
 * Floating Chart-First Ghost Bracket HUD:
 * Live $ risk, % equity, auto-sized lots, R:R to TP1/TP2, margin estimate,
 * side flip, TP2 toggle, and 1-tap Place Bracket.
 */
@Composable
internal fun GhostBracketHudBar(
    draft: BracketDraft,
    spec: CoreSpec,
    equity: Double,
    currency: String,
    armed: Boolean,
    busy: Boolean,
    onUpdate: (BracketDraft) -> Unit,
    onPlace: (BracketDraft, Double) -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val metrics = remember(draft, spec, equity) { ChartBracketPlanner.evaluate(draft, spec, equity) }
    val digits = spec.digits.coerceIn(0, 6)
    val accent = if (draft.isBuy) ProfitGreen else LossRed
    Surface(
        modifier = modifier.fillMaxWidth().padding(horizontal = 8.dp),
        shape = RoundedCornerShape(Radius.card),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.96f),
        border = BorderStroke(1.5.dp, accent.copy(alpha = 0.65f)),
        tonalElevation = 6.dp,
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    if (draft.isBuy) "▲ BUY BRACKET" else "▼ SELL BRACKET",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.Bold,
                    color = accent,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = { onUpdate(draft.flipped()) }) { Text("Flip") }
                TextButton(onClick = {
                    val nextTp2 = if (draft.tp2 != null) null else draft.tp1 + (draft.tp1 - draft.entry)
                    onUpdate(draft.copy(tp2 = nextTp2))
                }) { Text(if (draft.tp2 != null) "− TP2" else "+ TP2") }
                TextButton(onClick = onCancel) { Text("✕") }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                BracketStat("Lots", String.format(Locale.UK, "%.2f", metrics.lots))
                BracketStat("Risk", Money.format(metrics.riskCash, currency) + String.format(Locale.UK, " (%.1f%%)", metrics.riskPctActual), LossRed)
                BracketStat("TP1 R:R", String.format(Locale.UK, "1:%.1f", metrics.rrTp1), ProfitGreen)
                metrics.rrTp2?.let { BracketStat("TP2 R:R", String.format(Locale.UK, "1:%.1f", it), ProfitGreen) }
                if (metrics.estimatedMargin > 0) BracketStat("Margin", Money.format(metrics.estimatedMargin, currency))
            }
            Text(
                "Drag Entry (%.${digits}f), SL (%.${digits}f), TP1 (%.${digits}f) lines directly on the chart".format(
                    Locale.UK, draft.entry, draft.sl, draft.tp1,
                ),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            // Risk % quick chips
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (pct in listOf(0.25, 0.5, 1.0, 2.0)) {
                    FilterChip(
                        selected = abs(draft.riskPct - pct) < 0.01,
                        onClick = { onUpdate(draft.copy(riskPct = pct)) },
                        label = { Text("${pct}%", style = MaterialTheme.typography.labelSmall) },
                    )
                }
                Spacer(Modifier.weight(1f))
                Button(
                    enabled = metrics.valid && armed && !busy,
                    colors = ButtonDefaults.buttonColors(containerColor = accent, contentColor = readableOn(accent)),
                    onClick = { onPlace(draft, metrics.lots) },
                    shape = RoundedCornerShape(Radius.control),
                ) { Text(if (busy) "Placing…" else if (!armed) "Arm to place" else "Place") }
            }
            metrics.error?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = LossRed)
            }
        }
    }
}

@Composable
private fun BracketStat(label: String, value: String, color: androidx.compose.ui.graphics.Color = MaterialTheme.colorScheme.onSurface) {
    Column {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = color)
    }
}

/**
 * Floating 1-tap action pill for a selected open position directly on the chart:
 * Live P&L + BE / 50% / Close / Reverse / Export annotated trade card.
 */
@Composable
internal fun FloatingPositionActionPill(
    position: CorePosition,
    currency: String,
    canBe: Boolean,
    canHalf: Boolean,
    armed: Boolean,
    onBe: () -> Unit,
    onHalf: () -> Unit,
    onClose: () -> Unit,
    onReverse: () -> Unit,
    onCard: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier.fillMaxWidth().padding(horizontal = 8.dp),
        shape = RoundedCornerShape(Radius.pill),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.96f),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
        tonalElevation = 6.dp,
    ) {
        Row(
            Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                (if (position.isBuy) "▲ " else "▼ ") + Money.words(position.net, currency),
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.Bold,
                color = if (position.net >= 0) ProfitGreen else LossRed,
                modifier = Modifier.padding(end = 6.dp),
            )
            if (canBe && armed) FilledTonalButton(onClick = onBe, contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp)) { Text("BE") }
            if (canHalf && armed) FilledTonalButton(onClick = onHalf, contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp)) { Text("50%") }
            if (armed) FilledTonalButton(
                onClick = onClose,
                colors = ButtonDefaults.filledTonalButtonColors(containerColor = LossRed.copy(alpha = 0.16f), contentColor = LossRed),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
            ) { Text("Close") }
            if (armed) TextButton(onClick = onReverse, contentPadding = PaddingValues(horizontal = 8.dp)) { Text("Reverse") }
            TextButton(onClick = onCard, contentPadding = PaddingValues(horizontal = 8.dp)) { Text("Card") }
            TextButton(onClick = onDismiss, contentPadding = PaddingValues(horizontal = 6.dp)) { Text("✕") }
        }
    }
}

/**
 * Quiet Profit-Protection Radar badge: appears only when live structure shifts
 * against an open trade (CHoCH/MSS) or high-impact news is < 15 minutes away.
 */
@Composable
internal fun ProfitRadarBanner(
    signal: RadarSignal,
    digits: Int,
    armed: Boolean,
    onTrailSwing: (Double) -> Unit,
    onBankHalf: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val tint = if (signal.severity == RadarSeverity.ALERT) WarnAmber else MaterialTheme.colorScheme.primary
    Surface(
        modifier = modifier.fillMaxWidth().padding(horizontal = 8.dp),
        shape = RoundedCornerShape(Radius.panel),
        color = tint.copy(alpha = 0.14f),
        border = BorderStroke(1.dp, tint.copy(alpha = 0.55f)),
    ) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("▲ ${signal.headline}", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold, color = tint, modifier = Modifier.weight(1f))
                TextButton(onClick = onDismiss, contentPadding = PaddingValues(horizontal = 6.dp)) { Text("Hide") }
            }
            Text(signal.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (armed && (signal.suggestedSwingStop != null || signal.canBankHalf)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    signal.suggestedSwingStop?.let { stop ->
                        OutlinedButton(onClick = { onTrailSwing(stop) }, contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp)) {
                            Text("Trail to ${String.format(Locale.UK, "%.${digits.coerceIn(0, 6)}f", stop)}")
                        }
                    }
                    if (signal.canBankHalf) {
                        OutlinedButton(onClick = onBankHalf, contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp)) {
                            Text("Bank 50%")
                        }
                    }
                }
            }
        }
    }
}

/**
 * Interactive Bar Replay Practice Deck:
 * Play/Pause, Step, Speed 1x–20x, Market Buy/Sell brackets, Close All,
 * live session equity sparkline, Win Rate, Avg R, and Rulebook Adherence %.
 */
@Composable
internal fun BarReplayDeck(
    replay: BarReplaySession,
    digits: Int,
    onUpdate: (BarReplaySession) -> Unit,
    onExit: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val stats = remember(replay.balance, replay.equity, replay.closedTrades.size, replay.equityCurve.size) { replay.stats() }
    val px = replay.currentBar?.close ?: 0.0
    val stepDist = replay.pipSize * 25.0
    Surface(
        modifier = modifier.fillMaxWidth().padding(horizontal = 8.dp),
        shape = RoundedCornerShape(Radius.card),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.96f),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.55f)),
        tonalElevation = 6.dp,
    ) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Bar Replay Practice", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary, modifier = Modifier.weight(1f))
                Text("${replay.cursor}/${replay.bars.size}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                TextButton(onClick = onExit, contentPadding = PaddingValues(horizontal = 8.dp)) { Text("Exit") }
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(
                        "Eq ${String.format(Locale.UK, "%.2f", stats.equity)} · ${stats.totalTrades}T · WR ${String.format(Locale.UK, "%.0f%%", stats.winRatePct)} · Avg ${String.format(Locale.UK, "%+.2fR", stats.avgR)}",
                        style = MaterialTheme.typography.labelMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        "Max DD ${String.format(Locale.UK, "%.1f%%", stats.maxDrawdownPct)} · Rulebook ${String.format(Locale.UK, "%.0f%%", stats.ruleAdherencePct)} · Open ${replay.openOrders.size}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (stats.equityCurve.size >= 2) {
                    val col = if (stats.equity >= replay.startBalance) ProfitGreen else LossRed
                    Canvas(Modifier.size(64.dp, 26.dp)) {
                        val lo = stats.equityCurve.min()
                        val hi = stats.equityCurve.max()
                        val span = (hi - lo).takeIf { it > 0 } ?: 1.0
                        val path = Path()
                        stats.equityCurve.forEachIndexed { i, v ->
                            val x = size.width * i / (stats.equityCurve.size - 1).coerceAtLeast(1)
                            val y = size.height - ((v - lo) / span).toFloat() * size.height
                            if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
                        }
                        drawPath(path, col, style = Stroke(width = 2.dp.toPx()))
                    }
                }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Button(
                    onClick = { onUpdate(replay.copy(playing = !replay.playing)) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                ) { Text(if (replay.playing) "Pause" else "Play") }
                OutlinedButton(
                    onClick = { onUpdate(replay.stepForward()) },
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                ) { Text("Step +1") }
                for (sp in BarReplaySession.SPEEDS) {
                    FilterChip(
                        selected = replay.speed == sp,
                        onClick = { onUpdate(replay.withSpeed(sp)) },
                        label = { Text("${sp}x", style = MaterialTheme.typography.labelSmall) },
                    )
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Button(
                    enabled = px > 0,
                    colors = ButtonDefaults.buttonColors(containerColor = ProfitGreen, contentColor = readableOn(ProfitGreen)),
                    onClick = { onUpdate(replay.placeMarket(true, sl = px - stepDist, tp1 = px + stepDist * 1.5, tp2 = px + stepDist * 3.0)) },
                    modifier = Modifier.weight(1f),
                    contentPadding = PaddingValues(horizontal = 8.dp),
                ) { Text("Sim Buy") }
                Button(
                    enabled = px > 0,
                    colors = ButtonDefaults.buttonColors(containerColor = LossRed, contentColor = readableOn(LossRed)),
                    onClick = { onUpdate(replay.placeMarket(false, sl = px + stepDist, tp1 = px - stepDist * 1.5, tp2 = px - stepDist * 3.0)) },
                    modifier = Modifier.weight(1f),
                    contentPadding = PaddingValues(horizontal = 8.dp),
                ) { Text("Sim Sell") }
                if (replay.openOrders.isNotEmpty()) {
                    OutlinedButton(
                        onClick = { onUpdate(replay.closeAllAtMarket()) },
                        contentPadding = PaddingValues(horizontal = 10.dp),
                    ) { Text("Close") }
                }
            }
        }
    }
}

/**
 * Multi-Account Switcher + Prop-Firm DD/Target Tracker + Local Copier Sheet.
 */
@Composable
internal fun PropSwitcherSheet(
    accounts: List<TradingAccount>,
    activeId: String,
    state: CoreState?,
    onSwitch: (TradingAccount) -> Unit,
    onAddAccount: () -> Unit,
    onInfo: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val active = accounts.firstOrNull { it.id == activeId } ?: accounts.firstOrNull()
    var propRules by remember(active?.id) {
        mutableStateOf(active?.let { PropAndCopierStore.loadPropRules(context, it.id) } ?: PropAccountRules(""))
    }
    var editProp by remember { mutableStateOf(false) }

    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Text("Accounts & Prop Guard", style = MaterialTheme.typography.headlineSmall)
        if (active != null && state != null) {
            val dayStart = state.today?.startEquity?.takeIf { it > 0 } ?: state.balance
            val effectiveRules = if (propRules.enabled) propRules else propRules.copy(startBalance = state.balance.coerceAtLeast(1.0))
            val prog = PropAccountMath.progress(effectiveRules, state.equity, dayStart)
            Surface(
                shape = RoundedCornerShape(Radius.card),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(active.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                        TextButton(onClick = { editProp = !editProp }) { Text(if (editProp) "Done" else "Prop limits") }
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        BracketStat("Daily DD left", Money.format(prog.dailyDdRemainingCash, state.currency), if (prog.dailyDdUsedPct > 75) LossRed else ProfitGreen)
                        BracketStat("Max DD left", Money.format(prog.maxDdRemainingCash, state.currency), if (prog.maxDdUsedPct > 75) LossRed else ProfitGreen)
                        BracketStat("Target", String.format(Locale.UK, "%.0f%%", prog.profitProgressPct), MaterialTheme.colorScheme.primary)
                    }
                    if (editProp) {
                        var startTxt by remember(propRules) { mutableStateOf(propRules.startBalance.toString()) }
                        var dailyTxt by remember(propRules) { mutableStateOf(propRules.dailyDdLimitPct.toString()) }
                        var maxTxt by remember(propRules) { mutableStateOf(propRules.maxDdLimitPct.toString()) }
                        var tgtTxt by remember(propRules) { mutableStateOf(propRules.profitTargetPct.toString()) }
                        OutlinedTextField(startTxt, { startTxt = it }, label = { Text("Challenge starting balance") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            OutlinedTextField(dailyTxt, { dailyTxt = it }, label = { Text("Daily DD %") }, singleLine = true, modifier = Modifier.weight(1f))
                            OutlinedTextField(maxTxt, { maxTxt = it }, label = { Text("Max DD %") }, singleLine = true, modifier = Modifier.weight(1f))
                            OutlinedTextField(tgtTxt, { tgtTxt = it }, label = { Text("Target %") }, singleLine = true, modifier = Modifier.weight(1f))
                        }
                        Button(
                            onClick = {
                                val next = propRules.copy(
                                    accountId = active.id,
                                    startBalance = startTxt.toDoubleOrNull() ?: propRules.startBalance,
                                    dailyDdLimitPct = dailyTxt.toDoubleOrNull() ?: propRules.dailyDdLimitPct,
                                    maxDdLimitPct = maxTxt.toDoubleOrNull() ?: propRules.maxDdLimitPct,
                                    profitTargetPct = tgtTxt.toDoubleOrNull() ?: propRules.profitTargetPct,
                                    enabled = true,
                                )
                                propRules = next
                                PropAndCopierStore.savePropRules(context, next)
                                editProp = false
                                onInfo("Prop challenge limits saved")
                            },
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text("Save challenge limits") }
                    }
                }
            }
        }

        SectionTitle("Switch MT5 account")
        for (a in accounts) {
            val isCurrent = a.id == activeId
            Surface(
                shape = RoundedCornerShape(Radius.panel),
                color = if (isCurrent) MaterialTheme.colorScheme.primary.copy(alpha = 0.10f) else MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, if (isCurrent) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline),
                modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.panel)).clickable {
                    if (!isCurrent) onSwitch(a)
                    onDismiss()
                },
            ) {
                Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text((if (isCurrent) "● " else "") + a.name, style = MaterialTheme.typography.titleSmall)
                        Text(Accounts.detail(a), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (!isCurrent) Text("Switch ›", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                }
            }
        }

        OutlinedButton(onClick = { onDismiss(); onAddAccount() }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
            Text("Manage or add MT5 account")
        }
    }
}
