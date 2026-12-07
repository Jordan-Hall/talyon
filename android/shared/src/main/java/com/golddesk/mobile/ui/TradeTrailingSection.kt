package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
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
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.TradeTrailModeDto
import com.golddesk.mobile.data.TradeTrailing
import com.golddesk.mobile.data.TradeTrailingStatus
import com.golddesk.mobile.data.TrailStart
import com.golddesk.mobile.data.TrailingLock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * One open position's own trailing stop, folded into one row of its manage
 * sheet ("Trailing stop · On · 20 pips behind") that opens in place: on or
 * off, when it starts (pips in profit or multiples of the risk), how far
 * behind price and in what steps. "Use the general setting" drops it again.
 * When the trade's channel has trailing turned off by its brand, everything
 * is shown but nothing can be changed.
 *
 * The setting is saved in this phone's engine, not sent to the broker (the
 * engine moves the broker stop later, as price goes), so it says "saved",
 * never "confirmed by the broker".
 */
@Composable
internal fun TradeTrailingSection(session: CoreSession, ticket: Long, hasStop: Boolean, open: Boolean, onToggle: () -> Unit, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var status by remember(ticket) { mutableStateOf<TradeTrailingStatus?>(null) }
    var draft by remember(ticket) { mutableStateOf(TradeTrailing()) }
    var busy by remember(ticket) { mutableStateOf(false) }
    var problem by remember(ticket) { mutableStateOf<String?>(null) }
    var saved by remember(ticket) { mutableStateOf<String?>(null) }
    var previewStop by remember(ticket) { mutableStateOf<String?>(null) }
    LaunchedEffect(ticket) {
        try {
            val s = session.client.tradeTrailing(ticket)
            status = s
            s.override?.let { draft = it }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { problem = trailingWords(e) }
    }
    val s = status
    FoldRow("Trailing stop", trailingSummary(s, problem), open, tag = "trade-trailing", onToggle = onToggle)
    if (!open) return
    if (s == null) {
        Hint(problem ?: "Loading this trade's trailing…")
        return
    }
    val locked = s.lockedChannel
    if (locked != null) Text(TrailingLock.message(BuildConfig.BRAND_NAME, locked), style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
    val editable = locked == null && !busy

    fun send(call: suspend () -> TradeTrailingStatus, done: String) {
        busy = true; problem = null; saved = null
        scope.launch {
            try {
                val next = call()
                status = next
                next.override?.let { draft = it }
                saved = done
                onInfo(done)
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { problem = trailingWords(e) }
            finally { busy = false }
        }
    }

    SwitchLine("Trail this trade", if (draft.enabled) "The stop follows price once the trade is in profit." else "Off: this trade is never trailed.", draft.enabled, editable) {
        draft = draft.copy(enabled = it); saved = null
    }
    if (draft.enabled) {
        val activeMode = draft.mode ?: TradeTrailModeDto("fixed_pips")
        PillChoice(
            listOf(
                "fixed_pips" to "Fixed pips",
                "atr_multiple" to "ATR",
                "candle_high_low" to "Candle H/L",
                "structure_swing" to "Swing",
                "step_ratchet" to "Step R",
            ),
            activeMode.kind,
            editable,
            { kind ->
                draft = draft.copy(
                    mode = when (kind) {
                        "atr_multiple" -> TradeTrailModeDto("atr_multiple", period = 14, multiplier = 1.5)
                        "candle_high_low" -> TradeTrailModeDto("candle_high_low", lookbackBars = 3, bufferPips = 3.0)
                        "structure_swing" -> TradeTrailModeDto("structure_swing", pivotLen = 2, bufferPips = 3.0)
                        "step_ratchet" -> TradeTrailModeDto("step_ratchet", stepR = 1.0, lockR = 0.5)
                        else -> null
                    },
                )
                saved = null; previewStop = null
            },
        )
        PillChoice(listOf("pips" to "After pips in profit", "r" to "After times the risk"), draft.start.unit, editable && hasStop, { unit ->
            draft = draft.copy(start = TrailStart(unit, if (unit == "r") 1.0 else 30.0)); saved = null
        })
        if (!hasStop) Hint("Times the risk needs a stop on the trade.")
        val r = draft.start.unit == "r"
        StepperLine(if (r) "Start at" else "Start after", draft.start.value, step = if (r) 0.25 else 5.0, min = if (r) 0.25 else 0.0,
            max = if (r) 20.0 else 10_000.0, unit = if (r) "R" else " pips", enabled = editable) {
            draft = draft.copy(start = draft.start.copy(value = it)); saved = null
        }
        when (activeMode.kind) {
            "atr_multiple" -> {
                StepperLine("ATR multiple", activeMode.multiplier ?: 1.5, step = 0.25, min = 0.5, max = 10.0, unit = "×", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(multiplier = it)); saved = null
                }
            }
            "candle_high_low" -> {
                StepperLine("Candle lookback", (activeMode.lookbackBars ?: 3).toDouble(), step = 1.0, min = 1.0, max = 20.0, unit = " bars", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(lookbackBars = it.toInt())); saved = null
                }
                StepperLine("Buffer behind", activeMode.bufferPips ?: 3.0, step = 1.0, min = 0.0, max = 100.0, unit = " pips", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(bufferPips = it)); saved = null
                }
            }
            "structure_swing" -> {
                StepperLine("Swing pivot bars", (activeMode.pivotLen ?: 2).toDouble(), step = 1.0, min = 1.0, max = 10.0, unit = " bars", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(pivotLen = it.toInt())); saved = null
                }
                StepperLine("Buffer behind", activeMode.bufferPips ?: 3.0, step = 1.0, min = 0.0, max = 100.0, unit = " pips", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(bufferPips = it)); saved = null
                }
            }
            "step_ratchet" -> {
                StepperLine("Ratchet every", activeMode.stepR ?: 1.0, step = 0.25, min = 0.25, max = 10.0, unit = "R", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(stepR = it)); saved = null
                }
                StepperLine("Lock profit", activeMode.lockR ?: 0.5, step = 0.25, min = 0.0, max = 10.0, unit = "R", enabled = editable) {
                    draft = draft.copy(mode = activeMode.copy(lockR = it)); saved = null
                }
            }
            else -> {
                StepperLine("Distance behind", draft.distancePips, step = 5.0, min = 1.0, max = 10_000.0, unit = " pips", enabled = editable) {
                    draft = draft.copy(distancePips = it); saved = null
                }
            }
        }
        StepperLine("Moves in steps of", draft.stepPips, step = 1.0, min = 1.0, max = 1_000.0, unit = " pips", enabled = editable) {
            draft = draft.copy(stepPips = it); saved = null
        }
        TextButton(
            onClick = {
                scope.launch {
                    val m = activeMode
                    val payload = when (m.kind) {
                        "atr_multiple" -> buildJsonObject { put("mode", "atr_multiple"); put("atr", 1.5); put("multiplier", m.multiplier ?: 1.5) }
                        "candle_high_low" -> buildJsonObject { put("mode", "candle_high_low"); put("recent_high", 0.0); put("recent_low", 0.0); put("buffer_pips", m.bufferPips ?: 3.0) }
                        "structure_swing" -> buildJsonObject { put("mode", "structure_swing"); put("swing_high", 0.0); put("swing_low", 0.0); put("buffer_pips", m.bufferPips ?: 3.0) }
                        "step_ratchet" -> buildJsonObject { put("mode", "step_ratchet"); put("initial_risk_price", 1.0); put("step_r", m.stepR ?: 1.0); put("lock_r", m.lockR ?: 0.5) }
                        else -> buildJsonObject { put("mode", "fixed_pips"); put("distance_pips", draft.distancePips); put("activate_after_pips", if (draft.start.unit == "pips") draft.start.value else 0.0) }
                    }
                    runCatching { session.client.trailPreview(ticket, payload, apply = false) }
                        .onSuccess { res ->
                            val nextSl = res["next_sl"]?.jsonPrimitive?.doubleOrNull
                            previewStop = if (nextSl != null && nextSl > 0.0) "Next computed stop: ${plainNumber(nextSl)}" else "No stop tightening due at current price"
                        }
                        .onFailure { previewStop = "Preview unavailable" }
                }
            },
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) { Text("Preview ${activeMode.label()} stop now") }
        previewStop?.let { Hint(it) }
    }
    problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    saved?.let { Text("✓ $it", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface) }
    // Stacked, each full width: side by side, the long "general setting"
    // label left the weighted save button a squashed circle.
    OutlinedButton(
        onClick = { val t = draft; send({ session.client.setTradeTrailing(ticket, t) }, if (t.enabled) "Trailing saved on this phone for #$ticket" else "#$ticket will not trail") },
        enabled = editable,
        shape = RoundedCornerShape(Radius.control),
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("trailing-save"),
    ) { Text(if (busy) "Saving…" else "Save trailing") }
    if (s.override != null) TextButton(
        onClick = { send({ session.client.clearTradeTrailing(ticket) }, "#$ticket follows the general setting") },
        enabled = editable,
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
    ) { Text("Use the general setting instead") }
}

/** "Off", "On · 20 pips behind", "General setting": the fold's one-line answer. */
internal fun trailingSummary(s: TradeTrailingStatus?, problem: String?): String {
    val own = s?.override
    return when {
        s == null -> if (problem != null) "Unavailable" else "…"
        s.lockedChannel != null -> "Locked by channel"
        own == null -> "General setting"
        !own.enabled -> "Off"
        own.mode != null && own.mode.kind != "fixed_pips" -> "On · ${own.mode.label()}"
        else -> "On · ${plainNumber(own.distancePips)} pips behind"
    }
}

/** The engine's refusal of a trailing change, in a sentence. */
internal fun trailingWords(e: Throwable): String {
    val code = (e as? CoreError)?.error.orEmpty()
    return when {
        code.startsWith("trailing_not_allowed") -> "The brand has turned trailing off for this trade's channel."
        code.startsWith("no_such_position") -> "This trade is no longer open."
        code.startsWith("trailing_r_needs_stop") -> "A start in times the risk needs a stop on the trade."
        (e as? CoreError)?.code == 404 -> "The engine needs updating before a trade can have its own trailing."
        else -> e.message ?: "Trailing could not be changed."
    }
}
