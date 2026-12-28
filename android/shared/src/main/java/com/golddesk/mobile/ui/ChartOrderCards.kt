package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartOrder
import com.golddesk.mobile.chart.OneClickWords
import com.golddesk.mobile.chart.OrderDraft
import com.golddesk.mobile.chart.OrderLine
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.Money
import com.golddesk.mobile.data.SendState
import com.golddesk.mobile.data.TicketRuleLine
import com.golddesk.mobile.data.TicketRuleLines
import com.golddesk.mobile.data.TypedNumber
import com.golddesk.mobile.trading.TradeMath
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject
import java.util.UUID

/** An order that went out, kept whole: asked about again, it is this same one and never a second. [account] is the only one it may be sent on. */
internal data class SentOrder(val id: String, val account: String, val command: JsonObject, val riskCash: Double?, val words: String)

/** Where the order drawn on the chart stands once Place is pressed. */
internal class ChartOrderSending(private val session: CoreSession) {
    var busy by mutableStateOf(false); private set
    /** The broker's or the engine's no, in words, until the order is changed. */
    var refused by mutableStateOf<String?>(null)
    /** Sent, with no answer either way. No other order is drawn or sent from the chart until it is settled. */
    var waiting: SentOrder?
        get() = session.accountKey?.let { held[it] }
        private set(v) { val key = v?.account ?: session.accountKey ?: return; if (v == null) held.remove(key) else held[key] = v }

    /** The broker's answer, or null when the order is already on its way. */
    suspend fun send(order: SentOrder): SendState? {
        if (busy) return null
        if (order.account.isEmpty() || session.accountKey != order.account) { refused = "This is another account. Draw the order again."; return null }
        val again = held[order.account]?.id == order.id
        busy = true; refused = null
        try {
            // Asked about again, it is the same order, already agreed to.
            fun said(key: String) = (order.command[key] as? kotlinx.serialization.json.JsonPrimitive)?.content
            if (!again && !SizeAsk.ok(session, said("symbol").orEmpty(), said("volume")?.toDoubleOrNull() ?: 0.0)) return null
            val state = try {
                SendState.of(session.client.placeByHand(order.command, order.riskCash, order.id))
            } catch (e: CancellationException) {
                // Left the chart while it was out: it may have arrived.
                waiting = order
                throw e
            } catch (e: Throwable) { SendState.of(e, askedAgain = again) }
            waiting = if (state is SendState.Unknown) order else null
            if (state is SendState.Refused) refused = state.reason
            session.refresh()
            return state
        } finally { busy = false }
    }

    /** The trader has looked for themselves, or is on another account. */
    fun drop() { waiting = null; refused = null }

    private companion object {
        /** By account, for as long as the app runs: leaving the chart or switching account never loses one. */
        val held = androidx.compose.runtime.mutableStateMapOf<String, SentOrder>()
    }
}

/** "+ Order": which one, then a press on the chart sets its price. */
@Composable
internal fun OrderKindsSheet(onPick: (Boolean, String) -> Unit, onFullTicket: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        SettingsLink("▲ Buy limit", "Buy lower than now", onClick = { onPick(true, "limit") })
        SettingsLink("▼ Sell limit", "Sell higher than now", onClick = { onPick(false, "limit") })
        SettingsLink("▲ Buy stop", "Buy if it breaks up", onClick = { onPick(true, "stop") })
        SettingsLink("▼ Sell stop", "Sell if it breaks down", onClick = { onPick(false, "stop") })
        Hint("Pick one, then press its price on the chart. You can drag its lines before it is sent.")
        SettingsLink("Full ticket", "With stop limit and expiry", onClick = onFullTicket)
    }
}

/** A number being typed. Emptied, it is "not entered yet", never zero: zero would mean no stop. */
@Composable
private fun Figure(label: String, value: Double, digits: Int?, enabled: Boolean, modifier: Modifier, onValue: (Double) -> Unit) {
    fun shown(v: Double) = if (!v.isFinite() || v <= 0) "" else if (digits == null) TradeMath.format(v) else ChartOrder.price(v, digits)
    var typed by remember { mutableStateOf<Pair<String, Double>?>(null) }
    // What was typed stays as typed until the number changes from elsewhere, such as a dragged line.
    val text = typed?.takeIf { it.second == value || it.second.isNaN() && value.isNaN() }?.first ?: shown(value)
    OutlinedTextField(
        value = text, enabled = enabled, singleLine = true, label = { Text(label) }, modifier = modifier,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        onValueChange = { t ->
            val n = TypedNumber.read(t)?.takeIf { it > 0 } ?: Double.NaN
            typed = t to n
            onValue(n)
        },
    )
}

/** Says exactly what will be sent and where, and waits for a yes. */
@Composable
internal fun OrderCard(
    session: CoreSession,
    draft: OrderDraft,
    bid: Double,
    ask: Double,
    spec: CoreSpec,
    /** How much price the chart shows, so a new line lands in view. */
    range: Double,
    stopRule: String?,
    /** Why no order can be sent now, or null. */
    blocked: String?,
    /** "Account 123456, real money". */
    account: String,
    currency: String,
    sending: ChartOrderSending,
    onChange: (OrderDraft) -> Unit,
    onSend: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val d = spec.digits
    val problem = blocked ?: ChartOrder.problem(draft, bid, ask, spec, stopRule)
    val risk = ChartOrder.money(draft, OrderLine.STOP, spec)
    val words = ChartOrder.words(draft)
    val arrow = if (draft.buy) "▲" else "▼"
    val change: (OrderDraft) -> Unit = { sending.refused = null; onChange(it) }
    // The trader's own rules on this order, before it is sent. The engine checks them again on the order itself.
    var rules by remember { mutableStateOf<List<TicketRuleLine>>(emptyList()) }
    LaunchedEffect(draft.symbol, draft.buy, draft.lots, draft.sl, draft.tp) {
        if (!(draft.lots > 0)) { rules = emptyList(); return@LaunchedEffect }
        delay(400)
        val sl = draft.sl.takeIf { it.isFinite() } ?: 0.0
        val tp = draft.tp.takeIf { it.isFinite() } ?: 0.0
        rules = try { session.client.ruleStatus(draft.symbol, draft.buy, draft.lots, sl, tp) } catch (e: CancellationException) { throw e } catch (_: Exception) { rules }
    }
    ChartCard(modifier.testTag("chart-order-card")) {
        Text(
            "$arrow $words" + (if (draft.lots > 0) " ${TradeMath.format(draft.lots)} lots" else "") + (if (draft.entry > 0) " at ${ChartOrder.price(draft.entry, d)}" else ""),
            style = MaterialTheme.typography.titleMedium,
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Figure("Lots", draft.lots, null, !sending.busy, Modifier.weight(1f)) { change(draft.copy(lots = it)) }
            Figure("Price", draft.entry, d, !sending.busy, Modifier.weight(1f)) {
                change(if (it.isFinite() && draft.entry.isFinite()) ChartOrder.move(draft, OrderLine.ENTRY, it, bid, ask, d)
                    else if (it.isFinite()) draft.copy(entry = it, kind = ChartOrder.kindAt(draft.buy, it, bid, ask)) else draft.copy(entry = it))
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((line, label) in listOf(OrderLine.STOP to "Stop", OrderLine.TARGET to "Target")) Column(Modifier.weight(1f)) {
                fun set(v: Double) = if (line == OrderLine.STOP) draft.copy(sl = v) else draft.copy(tp = v)
                if (ChartOrder.priceOf(draft, line) == 0.0) TextButton(
                    enabled = !sending.busy && draft.entry > 0, onClick = { change(ChartOrder.addLine(draft, line, range, d)) }, modifier = Modifier.heightIn(min = MinTap),
                ) { Text("+ $label") }
                else {
                    Figure(label, ChartOrder.priceOf(draft, line), d, !sending.busy, Modifier.fillMaxWidth()) { change(set(it)) }
                    TextButton(enabled = !sending.busy, onClick = { change(set(0.0)) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove ${label.lowercase()}") }
                }
            }
        }
        Text(
            when {
                draft.sl == 0.0 -> "No stop set, so there is no set limit on the loss."
                risk == null -> "The money at risk can’t be worked out for this market."
                else -> "At the stop: ${Money.format(risk, currency, signed = true)}."
            } + if (account.isBlank()) "" else " $account.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        for (line in TicketRuleLines.shown(rules)) Text(
            (if (line.blocking) "▲ " else "") + line.words, style = MaterialTheme.typography.bodySmall,
            color = if (line.blocking) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant,
        )
        (problem ?: sending.refused?.let { "Refused: $it" })?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = WarnAmber, modifier = Modifier.testTag("chart-order-problem"))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = onCancel, enabled = !sending.busy, modifier = Modifier.heightIn(min = MinTap)) { Text("Cancel") }
            Button(
                onClick = onSend, enabled = problem == null && !sending.busy, modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("chart-order-place"),
                colors = ButtonDefaults.buttonColors(containerColor = if (draft.buy) ProfitGreen else LossRed),
            ) { Text(if (sending.busy) "Sending…" else "$arrow Place ${words.lowercase()}") }
        }
    }
}

/** An order was sent and nothing came back. The only safe thing is to ask about that same one. */
@Composable
internal fun OrderWaitingCard(sending: ChartOrderSending, onCheck: () -> Unit, onLeave: () -> Unit, modifier: Modifier = Modifier) {
    val order = sending.waiting ?: return
    ChartCard(modifier.testTag("chart-order-waiting")) {
        Text(if (order.account.startsWith("paper-")) "No answer from your paper account yet" else "No answer from your broker yet", style = MaterialTheme.typography.titleMedium)
        Text("${order.words}. It may have been placed. Checking asks about this same order, so it can’t be placed twice${if (order.account.startsWith("paper-")) "" else "; if it never arrived, checking sends it"}.", style = MaterialTheme.typography.bodyMedium)
        Button(onClick = onCheck, enabled = !sending.busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (sending.busy) "Checking…" else "Check again") }
        TextButton(onClick = onLeave, enabled = !sending.busy, modifier = Modifier.heightIn(min = MinTap)) { Text("Leave it, I’ll look under Trades") }
    }
}

@Composable
private fun ChartCard(modifier: Modifier, content: @Composable () -> Unit) = Surface(
    modifier = modifier.widthIn(max = 420.dp).fillMaxWidth(), shape = RoundedCornerShape(Radius.panel),
    color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline), tonalElevation = 6.dp,
) { Column(Modifier.heightIn(max = 380.dp).verticalScroll(rememberScrollState()).padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) { content() } }

/** Asked once, before Buy and Sell stop asking. */
@Composable
internal fun OneClickDialog(account: String, stopRule: String?, onYes: () -> Unit, onNo: () -> Unit) = AlertDialog(
    onDismissRequest = onNo,
    title = { Text(OneClickWords.TITLE) },
    text = { Text(OneClickWords.body(account, stopRule)) },
    confirmButton = { Button(onClick = onYes, modifier = Modifier.heightIn(min = MinTap)) { Text(OneClickWords.YES) } },
    dismissButton = { TextButton(onClick = onNo, modifier = Modifier.heightIn(min = MinTap)) { Text(OneClickWords.NO) } },
)

internal fun newSentOrder(draft: OrderDraft, spec: CoreSpec, label: String): SentOrder = SentOrder(
    id = UUID.randomUUID().toString(), account = draft.account, command = ChartOrder.command(draft),
    riskCash = ChartOrder.money(draft, OrderLine.STOP, spec)?.let { -it }?.takeIf { it > 0 },
    words = "${ChartOrder.words(draft)} ${TradeMath.format(draft.lots)} lots, $label at ${ChartOrder.price(draft.entry, spec.digits)}",
)
