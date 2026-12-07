package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.ReversalGuardRule
import com.golddesk.mobile.data.TradeReversalGuardStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * Per-single-trade Smart Reversal Protection section folded into the Manage sheet
 * right below Trailing stop. Lets the trader toggle Smart Reversal Protection ON/OFF
 * or customize its action, timeframe, profit threshold, and candle patterns live for
 * that single open trade at any time.
 */
@Composable
internal fun TradeReversalGuardSection(
    session: CoreSession,
    ticket: Long,
    open: Boolean,
    onToggle: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var status by remember(ticket) { mutableStateOf<TradeReversalGuardStatus?>(null) }
    var draft by remember(ticket) { mutableStateOf(ReversalGuardRule()) }
    var busy by remember(ticket) { mutableStateOf(false) }
    var problem by remember(ticket) { mutableStateOf<String?>(null) }
    var saved by remember(ticket) { mutableStateOf<String?>(null) }

    LaunchedEffect(ticket) {
        try {
            val s = session.client.tradeReversalGuard(ticket)
            status = s
            draft = s.override ?: s.effective
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            problem = reversalWords(e)
        }
    }

    val s = status
    FoldRow("Smart reversal guard", reversalSummary(s, problem), open, tag = "trade-reversal-guard", onToggle = onToggle)
    if (!open) return
    if (s == null) {
        Hint(problem ?: "Loading smart reversal protection…")
        return
    }

    fun send(call: suspend () -> TradeReversalGuardStatus, done: String) {
        busy = true; problem = null; saved = null
        scope.launch {
            try {
                val next = call()
                status = next
                draft = next.override ?: next.effective
                saved = done
                onInfo(done)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = reversalWords(e)
            } finally {
                busy = false
            }
        }
    }

    val sourceLabel = when (s.source) {
        "trade" -> "Custom for this trade"
        "strategy" -> "Inherited from strategy"
        "channel" -> "Inherited from signal channel"
        else -> "Inherited from account default"
    }
    Hint(sourceLabel)

    SwitchLine(
        title = "Protect this trade on reversal",
        sentence = if (draft.enabled) "Watches closed candles once in profit and alerts or protects." else "Off for this trade.",
        checked = draft.enabled,
        enabled = !busy,
    ) { on ->
        val next = draft.copy(enabled = on)
        draft = next
        // Instant 1-tap toggle for live trades!
        send(
            { session.client.setTradeReversalGuard(ticket, next) },
            if (on) "Smart reversal guard ON for #$ticket" else "Smart reversal guard OFF for #$ticket",
        )
    }

    if (draft.enabled) {
        ReversalGuardFields(
            rule = draft,
            enabled = !busy,
            onChange = { draft = it; saved = null },
        )
        OutlinedButton(
            onClick = {
                val r = draft
                send({ session.client.setTradeReversalGuard(ticket, r) }, "Smart reversal guard updated for #$ticket")
            },
            enabled = !busy,
            shape = RoundedCornerShape(Radius.control),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("reversal-guard-save"),
        ) { Text(if (busy) "Saving…" else "Save reversal guard") }
    }

    problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    saved?.let { Text("✓ $it", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface) }

    if (s.override != null) {
        TextButton(
            onClick = { send({ session.client.clearTradeReversalGuard(ticket) }, "#$ticket back to default reversal guard") },
            enabled = !busy,
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) { Text("Use strategy / channel / account default") }
    }
}

/** Shared compact controls for Smart Reversal Protection (used per-trade, account, strategy, and channel). */
@Composable
internal fun ReversalGuardFields(
    rule: ReversalGuardRule,
    enabled: Boolean = true,
    onChange: (ReversalGuardRule) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("When reversal candle closes", style = MaterialTheme.typography.labelLarge)
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for ((k, lbl) in listOf(
                "alert" to "Alert only",
                "tighten_sl" to "Tighten SL",
                "take_partial" to "Take 50% + BE",
                "auto_close" to "Auto-close",
            )) {
                FilterChip(
                    selected = rule.action == k,
                    enabled = enabled,
                    onClick = { onChange(rule.copy(action = k)) },
                    label = { Text(lbl, maxLines = 1, softWrap = false) },
                )
            }
        }
        Text("Closed candle timeframe", style = MaterialTheme.typography.labelLarge)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for ((k, lbl) in listOf("M5" to "5M", "M15" to "15M", "M30" to "30M", "H1" to "1H")) {
                FilterChip(
                    selected = rule.timeframe.equals(k, ignoreCase = true),
                    enabled = enabled,
                    onClick = { onChange(rule.copy(timeframe = k)) },
                    label = { Text(lbl, maxLines = 1) },
                    modifier = Modifier.weight(1f),
                )
            }
        }
        Text("Arm once in profit at least", style = MaterialTheme.typography.labelLarge)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (r in listOf(0.5, 1.0, 1.5, 2.0)) {
                FilterChip(
                    selected = kotlin.math.abs(rule.minProfitR - r) < 0.05,
                    enabled = enabled,
                    onClick = { onChange(rule.copy(minProfitR = r)) },
                    label = { Text("+${r}R", maxLines = 1) },
                    modifier = Modifier.weight(1f),
                )
            }
        }
        Text("Candle patterns watched", style = MaterialTheme.typography.labelLarge)
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            FilterChip(
                selected = rule.engulfing,
                enabled = enabled,
                onClick = { onChange(rule.copy(engulfing = !rule.engulfing)) },
                label = { Text("Engulfing") },
            )
            FilterChip(
                selected = rule.pinBar,
                enabled = enabled,
                onClick = { onChange(rule.copy(pinBar = !rule.pinBar)) },
                label = { Text("Pin bar / wick") },
            )
            FilterChip(
                selected = rule.strongClose,
                enabled = enabled,
                onClick = { onChange(rule.copy(strongClose = !rule.strongClose)) },
                label = { Text("Strong opposite") },
            )
        }
        Hint(
            when (rule.action) {
                "tighten_sl" -> "Moves your stop loss just behind the reversal candle (only when armed)."
                "take_partial" -> "Closes 50% at market and moves your stop to breakeven (only when armed)."
                "auto_close" -> "Closes the full position at market automatically (only when armed)."
                else -> "Sends an instant push alert with your live R profit and price — never closes automatically."
            },
        )
    }
}

internal fun reversalActionLabel(action: String): String = when (action) {
    "tighten_sl" -> "Tighten SL"
    "take_partial" -> "Take 50%"
    "auto_close" -> "Auto-close"
    else -> "Alert"
}

internal fun reversalSummary(s: TradeReversalGuardStatus?, problem: String?): String {
    if (s == null) return if (problem != null) "Unavailable" else "…"
    val eff = s.effective
    val prefix = if (s.override != null) "" else "${s.source.replaceFirstChar { it.uppercase() }} · "
    return if (!eff.enabled) "${prefix}Off"
    else "${prefix}On · ${eff.timeframe} · +${plainNumber(eff.minProfitR)}R · ${reversalActionLabel(eff.action)}"
}

internal fun reversalWords(e: Throwable): String {
    val code = (e as? CoreError)?.error.orEmpty()
    return when {
        code.startsWith("no_such_position") -> "This trade is no longer open."
        (e as? CoreError)?.code == 404 -> "Update the engine to manage smart reversal protection per trade."
        else -> e.message ?: "Could not update smart reversal protection."
    }
}
