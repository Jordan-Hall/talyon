package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.golddesk.mobile.data.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.Locale
import kotlin.math.abs

// ---- 1. Prop-Firm Guardian HUD & Settings Sheet (backed by gd-propguard) ----

@Composable
fun PropGuardHudCard(
    session: CoreSession,
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var guard by remember(session) { mutableStateOf<PropGuardResponse?>(null) }
    LaunchedEffect(session, session.state?.equity, session.state?.positions?.size) {
        runCatching { session.client.propGuard() }.onSuccess { guard = it }
    }
    val g = guard
    val rules = g?.rules
    val status = g?.status
    val currency = session.state?.currency.orEmpty()
    // A year of history is slow to read, so once for each limit.
    val asks = if (status?.customLimits == true && rules?.enabled == true && rules.consistencyCapPct > 0.0) rules.consistencyCapPct to rules.dayReset else null
    var bestDay by remember(session, asks) { mutableStateOf<String?>(null) }
    LaunchedEffect(session, asks) {
        if (asks == null) return@LaunchedEffect
        bestDay = try {
            session.client.propGuardBestDay()?.let { b -> OwnLimits.bestDay(b) { Money.format(it, currency) } }
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (_: Exception) {
            "Best day: not known, because your trade history could not be read."
        }
    }
    val accent = when (status?.level) {
        "blocked" -> LossRed
        "caution" -> WarnAmber
        "clear" -> ProfitGreen
        else -> MaterialTheme.colorScheme.outline
    }
    Surface(
        modifier = modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.card)).clickable { onOpenSettings() },
        shape = RoundedCornerShape(Radius.card),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, accent.copy(alpha = 0.55f)),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Account Guardian", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        if (rules?.enabled == true) "${rules.presetName} · ${if (rules.hardBlock) "Hard block on" else "Warnings only"}"
                        else "Off · Tap to pick an FTMO, FundedNext, Alpha Capital, The5ers or custom limit",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Text(
                    when (status?.level) {
                        "blocked" -> "✕ Blocked"
                        "caution" -> "! Caution"
                        "clear" -> "✓ Clear"
                        else -> "○ Off"
                    },
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.Bold,
                    color = if (status?.level in listOf("blocked", "caution", "clear")) accent else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (rules?.enabled == true && status != null) {
                GuardGaugeRow(
                    label = if (rules.custom != null) "Daily limit" else "Daily limit (${String.format(Locale.UK, "%.1f%%", rules.maxDailyLossPct)})",
                    usedPct = status.dailyLossUsedPct,
                    bufferText = status.dailyBufferCash?.let { "${Money.format(it, currency)} left" } ?: "No limit set",
                )
                GuardGaugeRow(
                    label = if (rules.custom != null) "Total drawdown" else "Max drawdown (${String.format(Locale.UK, "%.1f%%", rules.maxTotalDrawdownPct)})",
                    usedPct = status.totalDdUsedPct,
                    bufferText = status.totalBufferCash?.let { "${Money.format(it, currency)} left" } ?: "No limit set",
                )
                status.floor?.let {
                    val check = if (rules.custom?.trailDayEnd == true) " Check it against the figure your firm shows." else ""
                    Text("The lowest this account may go today: ${Money.format(it, currency)}.$check", style = MaterialTheme.typography.bodySmall)
                }
                bestDay?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                if (status.blockedReasons.isNotEmpty()) {
                    Text(status.blockedReasons.joinToString(" "), style = MaterialTheme.typography.bodySmall, color = LossRed)
                }
            }
        }
    }
}

@Composable
private fun GuardGaugeRow(label: String, usedPct: Double, bufferText: String) {
    val frac = (usedPct / 100.0).toFloat().coerceIn(0f, 1f)
    val barColor = when {
        usedPct >= 90.0 -> LossRed
        usedPct >= 70.0 -> WarnAmber
        else -> ProfitGreen
    }
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(bufferText, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
        }
        LinearProgressIndicator(
            progress = { frac },
            modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
            color = barColor,
            trackColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PropGuardSettingsSheet(
    session: CoreSession,
    onDismiss: () -> Unit,
    onInfo: (String) -> Unit,
    onError: (Throwable) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var presets by remember { mutableStateOf<List<PropRuleSetDto>>(emptyList()) }
    var draft by remember { mutableStateOf(PropRuleSetDto()) }
    // An engine from before limits in money would ignore them, so they are not offered on one.
    var takesOwn by remember { mutableStateOf(false) }
    var saved by remember { mutableStateOf(PropRuleSetDto()) }
    var own by remember { mutableStateOf<OwnLimits?>(null) }
    var busy by remember { mutableStateOf(false) }

    LaunchedEffect(session) {
        runCatching { session.client.propGuardPresets() }.onSuccess { presets = it }
        runCatching { session.client.propGuard() }.onSuccess {
            draft = it.rules
            saved = it.rules
            takesOwn = it.status.customLimits
            own = if (takesOwn && it.rules.enabled && it.rules.custom != null) OwnLimits.of(it.rules) else null
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Account Guardian", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            SettingsSearch(SettingsIndex.page("Account Guardian"), spacing = 12.dp, onLeave = onDismiss) {
            Text(
                "Blocks new trades before they can breach your daily loss, drawdown, session lockout, or news blackout limits.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                "Money paid in or out moves these limits by the same amount, because most firms measure from a fixed balance. Your own percentage rules keep their percentage instead.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (p in presets) {
                    FilterChip(
                        selected = own == null && draft.presetName == p.presetName && draft.enabled == p.enabled,
                        onClick = { own = null; draft = p.copy(blockedUtcHours = draft.blockedUtcHours) },
                        label = { Text(p.presetName) },
                    )
                }
                if (takesOwn) FilterChip(
                    selected = own != null,
                    onClick = { if (own == null) own = OwnLimits.of(saved) },
                    label = { Text("My own limits") },
                    modifier = Modifier.settingSpot("My own limits"),
                )
            }
            Row(Modifier.fillMaxWidth().settingSpot("Hard-block violating orders"), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Hard-block violating orders", style = MaterialTheme.typography.bodyMedium)
                Switch(checked = draft.hardBlock, onCheckedChange = { draft = draft.copy(hardBlock = it) })
            }
            own?.let { o -> OwnLimitsFields(o) { own = it } }
            if (draft.enabled && own == null) {
                var start by remember(draft.presetName, draft.enabled) {
                    mutableStateOf(if (draft.initialBalance > 0.0) String.format(Locale.UK, "%.2f", draft.initialBalance) else "")
                }
                OutlinedTextField(
                    value = start,
                    onValueChange = { v ->
                        start = v
                        v.replace(",", "").toDoubleOrNull()?.takeIf { it.isFinite() && it > 0.0 }?.let { draft = draft.copy(initialBalance = it) }
                    },
                    label = { Text("Starting balance of the account") },
                    supportingText = { Text("The balance the firm gave you, not today's. The limits are worked out from it.") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = String.format(Locale.UK, "%.1f", draft.maxDailyLossPct),
                        onValueChange = { v -> v.toDoubleOrNull()?.let { draft = draft.copy(maxDailyLossPct = it.coerceIn(0.0, 50.0)) } },
                        label = { Text("Daily DD %") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = String.format(Locale.UK, "%.1f", draft.maxTotalDrawdownPct),
                        onValueChange = { v -> v.toDoubleOrNull()?.let { draft = draft.copy(maxTotalDrawdownPct = it.coerceIn(0.0, 80.0)) } },
                        label = { Text("Max DD %") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = String.format(Locale.UK, "%.2f", draft.maxTradeRiskPct),
                        onValueChange = { v -> v.toDoubleOrNull()?.let { draft = draft.copy(maxTradeRiskPct = it.coerceIn(0.0, 25.0)) } },
                        label = { Text("Max trade %") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = draft.newsBlackoutMinutes.toString(),
                        onValueChange = { v -> v.toIntOrNull()?.let { draft = draft.copy(newsBlackoutMinutes = it.coerceIn(0, 60)) } },
                        label = { Text("News block min") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
            if ((draft.enabled || own != null) && draft.blockedUtcHours.isNotEmpty()) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("Locked UTC hours: ${draft.blockedUtcHours.sorted().joinToString { "%02d:00".format(it) }}", style = MaterialTheme.typography.bodySmall)
                    TextButton(onClick = { draft = draft.copy(blockedUtcHours = emptyList()) }) { Text("Clear") }
                }
            }
            Button(
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
                onClick = {
                    busy = true
                    scope.launch {
                        runCatching { (own?.build(saved.copy(hardBlock = draft.hardBlock, blockedUtcHours = draft.blockedUtcHours)) ?: draft).also { session.client.savePropGuard(it) } }
                            .onSuccess { onInfo(if (it.enabled) "${it.presetName} guardian active" else "Account guardian turned off"); onDismiss() }
                            .onFailure { onError(it) }
                        busy = false
                    }
                },
            ) { Text(if (busy) "Saving…" else "Save guardian rules") }
            }
            Spacer(Modifier.height(16.dp))
        }
    }
}

/** The ladder's size after a press. One that would leave the market's range changes nothing. */
internal fun lotsAfter(lots: Double, by: Int, spec: CoreSpec): Double {
    val step = spec.volumeStep.takeIf { it > 0 } ?: 0.01
    val next = OrderSize.exact(Math.round((lots + by * step) / step) * step)
    return if (OrderSize.problem(next, spec) == null) next else if (lots <= 0 && by > 0) spec.volumeMin else lots
}

/** Limits in money for a firm with no preset. */
@Composable
private fun OwnLimitsFields(o: OwnLimits, change: (OwnLimits) -> Unit) {
    @Composable
    fun box(label: String, value: String, help: String? = null, type: (String) -> OwnLimits) = OutlinedTextField(
        value = value,
        onValueChange = { change(type(it)) },
        label = { Text(label) },
        supportingText = help?.let { { Text(it) } },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        modifier = Modifier.fillMaxWidth(),
    )
    Text(
        "Copy these from your firm's rules. Leave empty what it does not have.",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    box(OwnLimits.START, o.start, "The balance the firm gave you, not today's.") { o.copy(start = it) }
    box(OwnLimits.DAILY, o.daily) { o.copy(daily = it) }
    box(OwnLimits.TOTAL, o.total) { o.copy(total = it) }
    Row(
        Modifier.fillMaxWidth().toggleable(value = o.trail, role = Role.Switch) { change(o.copy(trail = it)) },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("The lowest it may go moves up when a day ends on a new high", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Switch(checked = o.trail, onCheckedChange = null)
    }
    if (o.trail) {
        box(OwnLimits.LOCK, o.lock, "Often the starting balance.") { o.copy(lock = it) }
        box(OwnLimits.HIGH, o.high, "Empty if none has ended above the starting balance.") { o.copy(high = it) }
    }
    box(OwnLimits.BEST, o.best, "This one only warns you. It never stops a trade.") { o.copy(best = it) }
    Text("The firm's day starts at", style = MaterialTheme.typography.bodyMedium)
    Column(Modifier.selectableGroup()) {
        for ((key, words) in OwnLimits.RESETS) Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(selected = o.reset == key, role = Role.RadioButton) { change(o.copy(reset = key)) },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            RadioButton(selected = o.reset == key, onClick = null)
            Text(words, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

// ---- 2. Hold-to-Flatten Emergency Kill-Switch (1-second hold guard, backed by gd-orders) ----

@Composable
fun HoldToFlattenButton(
    enabled: Boolean,
    busy: Boolean,
    onTrigger: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var holding by remember { mutableStateOf(false) }
    var progress by remember { mutableFloatStateOf(0f) }

    LaunchedEffect(holding, enabled, busy) {
        if (!holding || !enabled || busy) {
            progress = 0f
            return@LaunchedEffect
        }
        val start = System.currentTimeMillis()
        while (holding && progress < 1f) {
            progress = ((System.currentTimeMillis() - start) / 1000f).coerceIn(0f, 1f)
            if (progress >= 1f) {
                holding = false
                onTrigger()
                break
            }
            delay(30)
        }
    }

    Surface(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(Radius.control))
            .pointerInput(enabled, busy) {
                detectTapGestures(
                    onPress = {
                        if (!enabled || busy) return@detectTapGestures
                        holding = true
                        tryAwaitRelease()
                        holding = false
                    },
                )
            },
        shape = RoundedCornerShape(Radius.control),
        color = LossRed.copy(alpha = if (enabled) 0.16f else 0.06f),
        border = BorderStroke(1.dp, LossRed.copy(alpha = if (enabled) 0.7f else 0.25f)),
    ) {
        Box(Modifier.fillMaxWidth()) {
            if (progress > 0f) {
                Box(
                    Modifier
                        .fillMaxWidth(progress)
                        .matchParentSize()
                        .background(LossRed.copy(alpha = 0.35f)),
                )
            }
            Text(
                when {
                    busy -> "Closing everything and disarming…"
                    holding -> "Keep holding…"
                    else -> "Hold to close everything and disarm"
                },
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.Bold,
                color = if (enabled) LossRed else MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(vertical = 11.dp, horizontal = 12.dp),
            )
        }
    }
}

// ---- 3. Slide-Out DOM Scalp Ladder on Chart (backed by CoreCommands + gd-orders + gd-positions) ----

@Composable
fun DomLadderPanel(
    symbol: String,
    quote: CoreTick?,
    spec: CoreSpec,
    positions: List<CorePosition>,
    orders: List<CoreOrder>,
    defaultLots: Double,
    armed: Boolean,
    onPlaceLimitOrStop: (isBuy: Boolean, price: Double, lots: Double) -> Unit,
    onFlattenSymbol: () -> Unit,
    onCancelSymbolPending: () -> Unit,
    onReverseLatest: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val digits = spec.digits.coerceIn(0, 6)
    val pip = spec.pipSize.takeIf { it > 0.0 } ?: 0.1
    val step = pip * 2.0
    val mid = quote?.let { (it.bid + it.ask) * 0.5 } ?: 0.0
    val levels = remember(mid, step) {
        if (mid <= 0.0) emptyList()
        else (-5..5).map { i -> mid + (5 - i) * step }
    }
    var lots by remember(defaultLots) { mutableDoubleStateOf(defaultLots) }

    Surface(
        modifier = modifier.width(220.dp),
        shape = RoundedCornerShape(Radius.card),
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.96f),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
        tonalElevation = 8.dp,
    ) {
        Column(Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("DOM · ${marketName(symbol)}", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f))
                TextButton(onClick = onClose, contentPadding = PaddingValues(4.dp)) { Text("✕") }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedButton(
                    onClick = { lots = lotsAfter(lots, -1, spec) },
                    contentPadding = PaddingValues(0.dp),
                    modifier = Modifier.size(28.dp),
                ) { Text("−") }
                Text(if (lots > 0) OrderSize.words(lots) else "Set size", style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center, modifier = Modifier.weight(1f))
                OutlinedButton(
                    onClick = { lots = lotsAfter(lots, 1, spec) },
                    contentPadding = PaddingValues(0.dp),
                    modifier = Modifier.size(28.dp),
                ) { Text("+") }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Buy", style = MaterialTheme.typography.labelSmall, color = ProfitGreen, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f), textAlign = TextAlign.Center)
                Text("Price", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1.2f), textAlign = TextAlign.Center)
                Text("Sell", style = MaterialTheme.typography.labelSmall, color = LossRed, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f), textAlign = TextAlign.Center)
            }
            levels.forEach { px ->
                val isMid = abs(px - mid) < step * 0.45
                val buyResting = orders.count { it.symbol.equals(symbol, true) && it.kind.startsWith("buy") && abs(it.price - px) < step * 0.5 }
                val sellResting = orders.count { it.symbol.equals(symbol, true) && it.kind.startsWith("sell") && abs(it.price - px) < step * 0.5 }
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(if (isMid) MaterialTheme.colorScheme.primary.copy(alpha = 0.14f) else Color.Transparent, RoundedCornerShape(4.dp))
                        .padding(vertical = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(4.dp))
                            .background(ProfitGreen.copy(alpha = if (buyResting > 0) 0.30f else 0.12f))
                            .clickable(enabled = armed) { onPlaceLimitOrStop(true, px, lots) }
                            .padding(vertical = 4.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (buyResting > 0) "B×$buyResting" else if (px < (quote?.ask ?: mid)) "BL" else "BS", fontSize = 10.sp, color = ProfitGreen, fontWeight = FontWeight.Bold)
                    }
                    Text(
                        String.format(Locale.UK, "%.${digits}f", px),
                        fontSize = 10.sp,
                        fontWeight = if (isMid) FontWeight.Bold else FontWeight.Normal,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.weight(1.2f),
                    )
                    Box(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(4.dp))
                            .background(LossRed.copy(alpha = if (sellResting > 0) 0.30f else 0.12f))
                            .clickable(enabled = armed) { onPlaceLimitOrStop(false, px, lots) }
                            .padding(vertical = 4.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (sellResting > 0) "S×$sellResting" else if (px > (quote?.bid ?: mid)) "SL" else "SS", fontSize = 10.sp, color = LossRed, fontWeight = FontWeight.Bold)
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                FilledTonalButton(
                    enabled = armed && positions.any { it.symbol.equals(symbol, true) },
                    onClick = onReverseLatest,
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                    modifier = Modifier.weight(1f),
                ) { Text("Flip", fontSize = 11.sp) }
                FilledTonalButton(
                    enabled = armed && orders.any { it.symbol.equals(symbol, true) },
                    onClick = onCancelSymbolPending,
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                    modifier = Modifier.weight(1f),
                ) { Text("Cxl", fontSize = 11.sp) }
                FilledTonalButton(
                    enabled = armed && positions.any { it.symbol.equals(symbol, true) },
                    onClick = onFlattenSymbol,
                    colors = ButtonDefaults.filledTonalButtonColors(containerColor = LossRed.copy(alpha = 0.18f), contentColor = LossRed),
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                    modifier = Modifier.weight(1f),
                ) { Text("Flat", fontSize = 11.sp) }
            }
        }
    }
}

// ---- 4. Multi-Symbol × Multi-Timeframe Confluence Scanner Matrix (backed by gd-scanner) ----

@Composable
fun ConfluenceMatrixPanel(
    session: CoreSession,
    symbols: List<String>,
    onSelectCell: (symbol: String, timeframe: String) -> Unit,
    modifier: Modifier = Modifier,
) {
    var matrix by remember(session) { mutableStateOf<ScannerMatrixResponse?>(null) }
    var loading by remember { mutableStateOf(false) }

    LaunchedEffect(session, symbols.joinToString(",")) {
        loading = true
        runCatching { session.client.scannerMatrix(symbols.take(12)) }.onSuccess { matrix = it }
        loading = false
    }

    val data = matrix
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(Radius.card),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Confluence scanner", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text("Trend + RSI + SuperTrend + Squeeze across timeframes. Tap any cell to open its chart.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (loading) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            }
            if (data == null || data.cells.isEmpty()) {
                Text("Load charts on your watched symbols to populate the multi-timeframe matrix.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                val byKey = data.cells.associateBy { it.symbol to it.timeframe }
                val tfs = data.timeframes.ifEmpty { listOf("M5", "M15", "H1", "H4", "D1") }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("Market", style = MaterialTheme.typography.labelSmall, modifier = Modifier.width(68.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    tfs.forEach { tf ->
                        Text(tf, style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center, modifier = Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                data.symbols.forEach { sym ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(marketName(sym), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.width(68.dp))
                        tfs.forEach { tf ->
                            val cell = byKey[sym to tf]
                            val tint = when (cell?.bias) {
                                "bullish" -> ProfitGreen
                                "bearish" -> LossRed
                                else -> MaterialTheme.colorScheme.onSurfaceVariant
                            }
                            Surface(
                                modifier = Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable { onSelectCell(sym, tf) },
                                shape = RoundedCornerShape(6.dp),
                                color = tint.copy(alpha = if (cell == null) 0.05f else 0.16f),
                            ) {
                                Column(Modifier.padding(vertical = 5.dp, horizontal = 2.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                                    Text(
                                        when (cell?.bias) {
                                            "bullish" -> "▲ ${cell.score}"
                                            "bearish" -> "▼ ${cell.score}"
                                            else -> "—"
                                        },
                                        fontSize = 10.sp,
                                        fontWeight = FontWeight.Bold,
                                        color = tint,
                                        maxLines = 1,
                                    )
                                    if (cell?.squeezeOn == true) {
                                        Text("SQZ", fontSize = 8.sp, color = WarnAmber, fontWeight = FontWeight.Bold)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---- 5. MAE/MFE Excursion + Losing-Hour Lockout + Broker Slippage Scorecard (gd-analytics + gd-exec-audit) ----

@Composable
fun ExcursionAndSlippageSection(
    session: CoreSession,
    days: Int = 30,
    onInfo: (String) -> Unit,
    onError: (Throwable) -> Unit,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    var excursion by remember(session, days) { mutableStateOf<ExcursionSummaryDto?>(null) }
    var heatmap by remember(session, days) { mutableStateOf<PerformanceHeatmapDto?>(null) }
    var quality by remember(session) { mutableStateOf<ExecutionQualityResponse?>(null) }

    LaunchedEffect(session, days) {
        val heatmapDays = days.coerceAtLeast(30)
        runCatching { session.client.analyticsExcursion(days) }.onSuccess { excursion = it }
        runCatching { session.client.analyticsHeatmap(heatmapDays) }.onSuccess { heatmap = it }
        runCatching { session.client.executionQuality() }.onSuccess { quality = it }
    }

    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        // MAE / MFE Card
        excursion?.takeIf { it.rows.isNotEmpty() }?.let { ex ->
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(Radius.card),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Excursion & exit efficiency (MAE / MFE)", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Column {
                            Text("Avg capture", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(String.format(Locale.UK, "%.0f%% of peak", ex.avgCapturePct), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, color = ProfitGreen)
                        }
                        Column(horizontalAlignment = Alignment.End) {
                            Text("Winners left on table", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(String.format(Locale.UK, "%.1f pips avg", ex.winnersAvgLeftPips), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, color = WarnAmber)
                        }
                    }
                    Text(
                        "Measured candle-by-candle across ${ex.rows.size} closed trades over the last $days days.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }

        // Losing UTC hours 1-tap lockout card
        heatmap?.takeIf { it.losingUtcHours.isNotEmpty() }?.let { hm ->
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(Radius.card),
                color = WarnAmber.copy(alpha = 0.12f),
                border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.55f)),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Weakest trading hours detected", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = WarnAmber)
                    Text(
                        "Hours with 3+ trades, net loss, and <40% win rate: ${hm.losingUtcHours.joinToString { "%02d:00 UTC".format(it) }}",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    OutlinedButton(
                        onClick = {
                            scope.launch {
                                runCatching {
                                    val cur = session.client.propGuard().rules
                                    val merged = (cur.blockedUtcHours + hm.losingUtcHours).distinct().sorted()
                                    session.client.savePropGuard(cur.copy(enabled = true, blockedUtcHours = merged))
                                }.onSuccess {
                                    onInfo("Locked out ${hm.losingUtcHours.size} losing UTC hour(s) in Account Guardian")
                                }.onFailure { onError(it) }
                            }
                        },
                    ) { Text("Lock out these hours in Account Guardian") }
                }
            }
        }

        // Broker Execution Quality & Slippage Scorecard
        quality?.takeIf { it.scorecards.isNotEmpty() }?.let { eq ->
            Surface(
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(Radius.card),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Broker fill speed & slippage scorecard", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    eq.scorecards.take(6).forEach { sc ->
                        val slipColor = if (sc.pricedFills == 0) MaterialTheme.colorScheme.onSurfaceVariant else if (sc.avgSlippagePips >= 0.0) ProfitGreen else LossRed
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                            Column(Modifier.weight(1f)) {
                                Text("${marketName(sc.symbol)} · ${sc.broker.ifBlank { "Broker" }}", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
                                Text(
                                    "${sc.filledOrders}/${sc.totalOrders} filled · Median ${String.format(Locale.UK, "%.0f", sc.medianFillMs)}ms (P95 ${String.format(Locale.UK, "%.0f", sc.p95FillMs)}ms)",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            Text(
                                if (sc.pricedFills == 0) "Slippage not known" else String.format(Locale.UK, "%+.2f pips", sc.avgSlippagePips),
                                style = MaterialTheme.typography.labelMedium,
                                fontWeight = FontWeight.Bold,
                                color = slipColor,
                            )
                        }
                    }
                }
            }
        }
    }
}

// ---- 6. Multi-Account Copier Rules Sheet (backed by gd-copier) ----

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CopierRulesSheet(
    session: CoreSession,
    onDismiss: () -> Unit,
    onInfo: (String) -> Unit,
    onError: (Throwable) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var rules by remember { mutableStateOf<List<FollowerRuleDto>>(emptyList()) }
    var newAccount by remember { mutableStateOf("") }
    var scaleMode by remember { mutableStateOf("risk_pct_match") }
    var invert by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<FollowerRuleDto?>(null) }
    removing?.let { r ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text("Remove ${r.accountId}?") },
            text = { Text("Its rule is removed once you save.") },
            confirmButton = { TextButton(onClick = { rules = rules - r; removing = null }) { Text("Remove", color = LossRed) } },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("Keep") } },
        )
    }

    LaunchedEffect(session) {
        runCatching { session.client.copierRules() }.onSuccess { rules = it }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("Trade copier", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Text(
                "Copying is not switched on in Talyon yet. You can set up which accounts would copy this one and how big; no trade is copied until it is.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            rules.forEachIndexed { idx, r ->
                Surface(
                    Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(Radius.control),
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                ) {
                    Row(Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(r.accountId, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold)
                            Text("Max slippage ${r.maxSlippagePips} pips${if (r.invert) " · Opposite way" else ""}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        Switch(checked = r.enabled, onCheckedChange = { on ->
                            rules = rules.toMutableList().also { it[idx] = r.copy(enabled = on) }
                        })
                        TextButton(onClick = { removing = r }) { Text("Remove", color = LossRed) }
                    }
                }
            }
            OutlinedTextField(
                value = newAccount,
                onValueChange = { newAccount = it },
                label = { Text("Account that copies (name or login)") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, lbl) in listOf("risk_pct_match" to "Same risk %", "equity_ratio" to "By account size", "fixed_lot" to "Always 0.01")) {
                    FilterChip(selected = scaleMode == k, onClick = { scaleMode = k }, label = { Text(lbl) })
                }
                FilterChip(selected = invert, onClick = { invert = !invert }, label = { Text("Opposite way") })
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(
                    enabled = newAccount.isNotBlank(),
                    onClick = {
                        val modeObj = when (scaleMode) {
                            "fixed_lot" -> buildJsonObject { put("mode", "fixed_lot"); put("value", 0.01) }
                            else -> buildJsonObject { put("mode", scaleMode) }
                        }
                        rules = rules + FollowerRuleDto(accountId = newAccount.trim(), enabled = true, scaleMode = modeObj, invert = invert)
                        newAccount = ""
                    },
                    modifier = Modifier.weight(1f),
                ) { Text("+ Add account") }
                Button(
                    onClick = {
                        scope.launch {
                            runCatching { session.client.saveCopierRules(rules) }
                                .onSuccess { onInfo("Saved. Nothing is copied yet."); onDismiss() }
                                .onFailure { onError(it) }
                        }
                    },
                    modifier = Modifier.weight(1f),
                ) { Text("Save") }
            }
            Spacer(Modifier.height(16.dp))
        }
    }
}
