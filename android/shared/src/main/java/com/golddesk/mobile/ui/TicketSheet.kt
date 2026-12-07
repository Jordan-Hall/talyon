package com.golddesk.mobile.ui


import androidx.compose.foundation.clickable
import androidx.compose.ui.platform.testTag
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.PartialLines
import com.golddesk.mobile.chart.PartialRow
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.PartialPointsRequest
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.Money
import com.golddesk.mobile.data.Sizing
import com.golddesk.mobile.data.TicketRuleLine
import com.golddesk.mobile.data.TicketRuleLines
import kotlinx.coroutines.delay
import com.golddesk.mobile.data.QuickTradeDefaults
import kotlinx.coroutines.launch
import java.util.Locale

/** Values a chart long-press hands to the ticket. */
data class TicketPrefill(
    val price: Double? = null, val buy: Boolean? = null, val type: String? = null,
    /** The assistant's request: size, stop and target are exactly these, and a field it did not give opens empty, never from the quick-trade defaults. */
    val assistant: Boolean = false,
    val lots: Double? = null, val sl: Double? = null, val tp: Double? = null, val riskPct: Double? = null,
)

/**
 * MT5-parity order ticket: market / limit / stop, lots or risk-% sizing,
 * SL/TP as price or pips, live risk & reward, confirm before send.
 */
@Composable
fun TicketSheet(
    session: CoreSession,
    symbol: String,
    prefill: TicketPrefill,
    defaults: QuickTradeDefaults,
    onRiskPctChanged: (Double) -> Unit,
    onDone: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val state = session.state
    // No spec yet means no money per pip: never guess one in dollars. Risk shows as
    // not known and risk sizing waits until the broker has sent the market's details.
    val spec = state?.specs?.get(symbol) ?: CoreSpec(symbol = symbol, tickValue = 0.0)
    val moneyKnown = spec.tickValue > 0
    val ccy = state?.currency.orEmpty()
    val name = rememberMarkets(session).label(symbol)
    val quote = session.quotes[symbol]
    val bid = quote?.bid ?: 0.0
    val ask = quote?.ask ?: 0.0
    val equity = state?.equity ?: 0.0
    val d = spec.digits

    var buy by remember { mutableStateOf(prefill.buy ?: true) }
    var type by remember {
        mutableStateOf(
            when {
                prefill.type != null -> prefill.type
                prefill.price == null -> "market"
                (prefill.buy ?: true) && prefill.price < ask -> "limit"
                (prefill.buy ?: true) -> "stop"
                prefill.price > bid -> "limit"
                else -> "stop"
            },
        )
    }
    var price by remember { mutableStateOf(prefill.price?.let { String.format(Locale.UK, "%.${d}f", it) } ?: "") }
    var limitPrice by remember { mutableStateOf("") }
    var expiry by remember { mutableStateOf("gtc") }
    val spoken = prefill.assistant
    var sizeMode by remember { mutableStateOf(if (spoken) (if (prefill.riskPct != null) "percent" else "lots") else defaults.mode) }
    val sizeByRisk = sizeMode != "lots"
    var riskPct by remember { mutableStateOf(if (spoken) prefill.riskPct?.let { AssistantModels.num(it) }.orEmpty() else defaults.riskPct.toString()) }
    var cashRisk by remember { mutableStateOf(if (spoken) "" else defaults.riskCash.toString()) }
    var lots by remember { mutableStateOf(if (spoken) prefill.lots?.let { AssistantModels.num(it) }.orEmpty() else defaults.lots.toString()) }
    val initialEntry = prefill.price ?: if (buy) ask else bid
    var slMode by remember { mutableStateOf(if (spoken) "price" else if (defaults.distanceUnit == "pips") "pips" else "price") }
    var sl by remember { mutableStateOf(if (spoken) prefill.sl?.let { AssistantModels.num(it) }.orEmpty() else if (defaults.distanceUnit == "pips") defaults.stopDistance.toString()
        else (initialEntry + (if (buy) -1 else 1) * defaults.stopDistance).toString()) }
    var tpMode by remember { mutableStateOf(if (spoken) "price" else if (defaults.distanceUnit == "pips") "pips" else "price") }
    var tp by remember { mutableStateOf(if (spoken) prefill.tp?.let { AssistantModels.num(it) }.orEmpty() else if (defaults.distanceUnit == "pips" || defaults.targetDistance == 0.0) defaults.targetDistance.toString()
        else (initialEntry + (if (buy) 1 else -1) * defaults.targetDistance).toString()) }
    var comment by remember { mutableStateOf("") }
    /** MT5's "fix the TP and SL ratio": while set, the target follows the stop at this many R. */
    var lockedRatio by remember { mutableStateOf<Double?>(null) }
    var confirm by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    // Partials to attach once the trade is in: the app takes them while it is connected.
    var partialsOpen by remember { mutableStateOf(false) }
    var partialsOn by remember { mutableStateOf(false) }
    var partialsEdited by remember { mutableStateOf(false) }
    var partialBreakeven by remember { mutableStateOf(true) }
    var partialRows by remember { mutableStateOf<List<PartialRow>>(emptyList()) }
    // What the broker records against the trade. A note of your own if you type
    // one, otherwise the same "mobile" tag the app has always used, so a manual
    // trade is still recognisable in the history and in reports.
    val orderComment = comment.trim().ifBlank { "mobile" }

    // The side-aware entry and limit/stop direction follow the price relative to market.
    val entry: Double = when (type) {
        "market" -> if (buy) ask else bid
        else -> price.toDoubleOrNull() ?: 0.0
    }
    val slPrice = if (slMode == "pips") Sizing.stopFromPips(spec, entry, sl.toDoubleOrNull() ?: 0.0, buy, true) else (sl.toDoubleOrNull() ?: 0.0)
    val tpPrice = if (tpMode == "pips") Sizing.stopFromPips(spec, entry, tp.toDoubleOrNull() ?: 0.0, buy, false) else (tp.toDoubleOrNull() ?: 0.0)
    val slPips = if (slPrice > 0 && entry > 0) Sizing.pipsBetween(spec, entry, slPrice) else 0.0
    val tpPips = if (tpPrice > 0 && entry > 0) Sizing.pipsBetween(spec, entry, tpPrice) else 0.0
    val requestedLots = lots.toDoubleOrNull() ?: 0.0
    val volume = when (sizeMode) {
        "percent" -> Sizing.lotsForRisk(equity, riskPct.toDoubleOrNull() ?: 0.0, slPips, spec)
        "cash" -> Sizing.lotsForCash(cashRisk.toDoubleOrNull() ?: 0.0, slPips, spec)
        else -> if (requestedLots.isFinite() && requestedLots >= spec.volumeMin) Sizing.roundVolume(spec, requestedLots) else 0.0
    }
    val riskCash = Sizing.riskCash(spec, volume, entry, slPrice)
    val rewardCash = if (tpPrice > 0) spec.pipValue(volume) * tpPips else 0.0
    val rr = if (riskCash > 0 && rewardCash > 0) rewardCash / riskCash else 0.0
    val kind = when (type) {
        "limit" -> if (buy) "buy_limit" else "sell_limit"
        "stop_limit" -> if (buy) "buy_stop_limit" else "sell_stop_limit"
        else -> if (buy) "buy_stop" else "sell_stop"
    }
    val limit = limitPrice.toDoubleOrNull() ?: 0.0
    val limitOk = type != "stop_limit" || (limit > 0 && if (buy) limit <= entry else limit >= entry)
    val expirySeconds: Long = when (expiry) {
        "day" -> (System.currentTimeMillis() / 1000) + 86_400
        "week" -> (System.currentTimeMillis() / 1000) + 7 * 86_400
        else -> 0L
    }
    val slOk = slPrice <= 0 || (if (buy) slPrice < entry && (type != "stop_limit" || slPrice < limit) else slPrice > entry && (type != "stop_limit" || slPrice > limit))
    val tpOk = tpPrice <= 0 || (if (buy) tpPrice > entry && (type != "stop_limit" || tpPrice > limit) else tpPrice < entry && (type != "stop_limit" || tpPrice < limit))
    val pendingOk = type == "market" || (entry > 0 && when (kind) {
        "buy_limit" -> entry < ask
        "sell_limit" -> entry > bid
        "buy_stop", "buy_stop_limit" -> entry > ask
        else -> entry < bid
    })
    val partialProblem = if (partialsOn) PartialLines.problem(buy, entry, partialRows) else null
    val canSend = volume > 0 && slPrice > 0 && slOk && tpOk && pendingOk && limitOk && partialProblem == null && !sending && (state?.engine?.armed == true)

    // The owner's rule status for this order, read before the tap (debounced; none on an older engine).
    var ruleLines by remember { mutableStateOf<List<TicketRuleLine>>(emptyList()) }
    // Until you edit them, the partial rows follow the entry, stop and target: a third and two thirds of the way, closing half then a quarter.
    LaunchedEffect(partialsOn, buy, String.format(Locale.UK, "%.${d}f", entry), slPrice, tpPrice) {
        if (partialsOn && !partialsEdited && entry > 0) partialRows = PartialLines.suggestRows(buy, entry, slPrice, tpPrice, spec.pipSize.takeIf { it > 0 } ?: 0.1, d)
    }
    LaunchedEffect(symbol, buy, volume, slPrice, tpPrice) {
        if (volume <= 0) { ruleLines = emptyList(); return@LaunchedEffect }
        delay(400)
        ruleLines = runCatching { session.client.ruleStatus(symbol, buy, volume, slPrice, tpPrice) }.getOrDefault(ruleLines)
    }

    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("$name${String.format(Locale.UK, "%.${d}f / %.${d}f", bid, ask)}", style = MaterialTheme.typography.titleMedium)
        if (state?.engine?.armed != true) Text("The account is disarmed. Arm it on the Account page first.", color = WarnAmber)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = buy, onClick = { buy = true }, label = { Text("Buy") }, colors = androidx.compose.material3.FilterChipDefaults.filterChipColors(selectedContainerColor = ProfitGreen.copy(alpha = 0.3f)))
            FilterChip(selected = !buy, onClick = { buy = false }, label = { Text("Sell") }, colors = androidx.compose.material3.FilterChipDefaults.filterChipColors(selectedContainerColor = LossRed.copy(alpha = 0.3f)))
        }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((t, label) in listOf("market" to "Market", "limit" to "Limit", "stop" to "Stop", "stop_limit" to "Stop limit")) {
                FilterChip(selected = type == t, onClick = { type = t }, label = { Text(label) })
            }
        }
        if (type != "market") {
            OutlinedTextField(
                value = price, onValueChange = { price = it },
                label = { Text(if (type == "stop_limit") "Stop price (arms the order)" else "Entry price") },
                singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                modifier = Modifier.fillMaxWidth(), isError = !pendingOk,
            )
        }
        if (type == "stop_limit") {
            OutlinedTextField(
                value = limitPrice, onValueChange = { limitPrice = it },
                label = { Text("Limit price (placed when the stop is hit)") },
                singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                modifier = Modifier.fillMaxWidth(), isError = !limitOk,
            )
        }
        if (type != "market") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Expires", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                for ((k, label) in listOf("gtc" to "Never", "day" to "In a day", "week" to "In a week")) {
                    FilterChip(selected = expiry == k, onClick = { expiry = k }, label = { Text(label) })
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = sizeMode == "lots", onClick = { sizeMode = "lots" }, label = { Text("Lots") })
            FilterChip(selected = sizeMode == "percent", onClick = { sizeMode = "percent" }, label = { Text("Risk %") })
            FilterChip(selected = sizeMode == "cash", onClick = { sizeMode = "cash" }, label = { Text("Cash risk") })
        }
        OutlinedTextField(value = when (sizeMode) { "percent" -> riskPct; "cash" -> cashRisk; else -> lots },
            onValueChange = { when (sizeMode) {
                "percent" -> { riskPct = it; it.toDoubleOrNull()?.takeIf { v -> v.isFinite() && v > 0 }?.let(onRiskPctChanged) }
                "cash" -> cashRisk = it
                else -> lots = it
            } }, label = { Text(when (sizeMode) { "percent" -> "% of equity"; "cash" -> "Risk (${state?.currency.orEmpty()})"; else -> "Lots" }) },
            singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            FilterChip(selected = slMode == "pips", onClick = { if (slMode != "pips") sl = slPips.toString(); slMode = "pips" }, label = { Text("SL pips") })
            FilterChip(selected = slMode == "price", onClick = { slMode = "price"; sl = if (slPrice > 0) String.format(Locale.UK, "%.${d}f", slPrice) else "" }, label = { Text("SL price") })
            OutlinedTextField(value = sl, onValueChange = { text ->
                sl = text
                // The target keeps its distance in R of the new stop.
                lockedRatio?.let { ratio ->
                    val stop = if (slMode == "pips") Sizing.stopFromPips(spec, entry, text.toDoubleOrNull() ?: 0.0, buy, true) else (text.toDoubleOrNull() ?: 0.0)
                    val pips = if (stop > 0 && entry > 0) Sizing.pipsBetween(spec, entry, stop) else 0.0
                    if (pips > 0) { tpMode = "pips"; tp = String.format(Locale.UK, "%.1f", ratio * pips) }
                }
            }, label = { Text(if (slMode == "pips") "pips" else "price") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f), isError = !slOk)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            FilterChip(selected = tpMode == "pips", onClick = { if (tpMode != "pips") tp = tpPips.toString(); tpMode = "pips" }, label = { Text("TP pips") })
            FilterChip(selected = tpMode == "price", onClick = { tpMode = "price"; tp = if (tpPrice > 0) String.format(Locale.UK, "%.${d}f", tpPrice) else "" }, label = { Text("TP price") })
            OutlinedTextField(value = tp, onValueChange = { tp = it }, label = { Text(if (tpMode == "pips") "pips (0 = none)" else "price") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f), isError = !tpOk)
        }
        // Keep the reward a set multiple of the risk while the stop moves.
        val ratioNow = if (slPips > 0 && tpPips > 0) tpPips / slPips else null
        FilterChip(
            selected = lockedRatio != null, enabled = lockedRatio != null || ratioNow != null,
            onClick = { lockedRatio = if (lockedRatio != null) null else ratioNow },
            label = { Text(lockedRatio?.let { "✓ Target kept at ${String.format(Locale.UK, "%.1f", it)} × the stop" } ?: "Keep the target at this R:R when the stop moves") },
        )
        OutlinedTextField(
            value = comment,
            onValueChange = { comment = it.take(31) },
            label = { Text("Comment (optional)") },
            singleLine = true,
            placeholder = { Text("mobile") },
            modifier = Modifier.fillMaxWidth(),
        )
        Text(
            buildString {
                append("Entry ${String.format(Locale.UK, "%.${d}f", entry)}  ·  ${String.format(Locale.UK, "%.2f", volume)} lots")
                append("\nSL ${String.format(Locale.UK, "%.${d}f", slPrice)} (${String.format(Locale.UK, "%.1f", slPips)} pips)  risk ${if (moneyKnown) Money.format(riskCash, ccy) else "not known yet"}")
                if (tpPrice > 0) append("\nTP ${String.format(Locale.UK, "%.${d}f", tpPrice)} (${String.format(Locale.UK, "%.1f", tpPips)} pips)  reward ${if (moneyKnown) Money.format(rewardCash, ccy) else "not known yet"}  R:R ${String.format(Locale.UK, "%.2f", rr)}")
                if (volume <= 0 && sizeByRisk) append(if (moneyKnown) "\nRisk budget too small for the minimum lot." else "\nWaiting for the broker's details for this market, so sizing by risk is not ready yet. Enter lots instead.")
                if (!slOk) append("\nStop must be on the losing side of the entry.")
                if (!pendingOk && type != "market") append("\nA ${kind.replace('_', ' ')} triggers ${if (buy) "above" else "below"} the market.")
                if (!limitOk) append("\nThe limit must be ${if (buy) "at or below" else "at or above"} the stop price.")
            },
            style = MaterialTheme.typography.bodySmall,
        )
        Column(Modifier.fillMaxWidth().testTag("ticket-partials")) {
            Row(Modifier.fillMaxWidth().clickable { partialsOpen = !partialsOpen }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Partials", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = Modifier.weight(1f))
                Text((if (partialsOn) "${partialRows.size} set" else "Off") + (if (partialsOpen) " · Hide" else " · Show"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (partialsOpen) {
                SwitchLine("Take partials with this trade", "A share of the trade closes at each price on the way to the target.", partialsOn) { on ->
                    partialsOn = on
                    if (on && partialRows.isEmpty() && entry > 0) partialRows = PartialLines.suggestRows(buy, entry, slPrice, tpPrice, spec.pipSize.takeIf { it > 0 } ?: 0.1, d)
                }
                if (partialsOn) {
                    partialRows.forEachIndexed { i, row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            OutlinedTextField(value = row.price, onValueChange = { v -> partialsEdited = true; partialRows = partialRows.mapIndexed { j, r -> if (j == i) r.copy(price = v) else r } },
                                label = { Text("TP${i + 1} price") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f))
                            OutlinedTextField(value = row.pct, onValueChange = { v -> partialsEdited = true; partialRows = partialRows.mapIndexed { j, r -> if (j == i) r.copy(pct = v) else r } },
                                label = { Text("Close %") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(0.6f))
                            TextButton(onClick = { partialsEdited = true; partialRows = partialRows.filterIndexed { j, _ -> j != i } }) { Text("Remove") }
                        }
                    }
                    if (partialRows.size < PartialLines.MAX_POINTS) TextButton(onClick = {
                        partialsEdited = true
                        val last = partialRows.lastOrNull()?.price?.toDoubleOrNull() ?: entry
                        val pip = spec.pipSize.takeIf { it > 0 } ?: 0.1
                        partialRows = partialRows + PartialRow(String.format(Locale.UK, "%.${d}f", last + (if (buy) 1 else -1) * pip * 100), "10")
                    }) { Text("+ Add a partial") }
                    SwitchLine("Move stop to breakeven after the first", "Once the first partial is taken, the rest of the trade cannot lose.", partialBreakeven) { partialBreakeven = it }
                    partialProblem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
                }
                Hint(PartialLines.NOTE)
            }
        }
        for (shown in TicketRuleLines.shown(ruleLines)) {
            Text(shown.words, style = MaterialTheme.typography.bodySmall, color = if (shown.blocking) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { confirm = true }, enabled = canSend, colors = ButtonDefaults.buttonColors(containerColor = if (buy) ProfitGreen else LossRed), modifier = Modifier.weight(1f)) {
                Text(if (type == "market") (if (buy) "BUY at market" else "SELL at market") else "Place ${kind.replace('_', ' ')}")
            }
            TextButton(onClick = onDone) { Text("Cancel") }
        }
    }

    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("Confirm ${if (buy) "buy" else "sell"} $name") },
            text = { Text("${String.format(Locale.UK, "%.2f", volume)} lots ${if (type == "market") "at market" else "$type @ ${String.format(Locale.UK, "%.${d}f", entry)}"}\nSL ${String.format(Locale.UK, "%.${d}f", slPrice)}${if (tpPrice > 0) "  TP ${String.format(Locale.UK, "%.${d}f", tpPrice)}" else ""}\nRisk ${if (moneyKnown) Money.format(riskCash, ccy) else "not known yet"}") },
            confirmButton = {
                Button(onClick = {
                    confirm = false; sending = true
                    scope.launch {
                        // One truth for the outcome: confirmed (with the ticket),
                        // refused (with the reason) or not confirmed yet. Never
                        // "sent" for a trade the broker has not taken.
                        val what = "${if (buy) "Buy" else "Sell"} $name ${String.format(Locale.UK, "%.2f", volume)} lots"
                        var answer: com.golddesk.mobile.data.BrokerResult? = null
                        val state = runCatching {
                            val cmd = if (type == "market") CoreCommands.market(symbol, buy, volume, slPrice, tpPrice, orderComment)
                            else CoreCommands.pending(symbol, kind, volume, entry, slPrice, tpPrice, stopLimit = limit, expiry = expirySeconds, comment = orderComment)
                            session.client.mutate(cmd, riskCash = riskCash.takeIf { moneyKnown && it > 0 }).also { answer = it }
                        }.fold({ com.golddesk.mobile.data.SendState.of(it) }, { com.golddesk.mobile.data.SendState.of(it) })
                        if (state is com.golddesk.mobile.data.SendState.Refused) onError(IllegalStateException("$what: ${state.words()}"))
                        else {
                            onInfo("$what: ${state.words()}")
                            // Partials go on after the trade is in: a market order's position ticket from its fill, a pending order's own ticket.
                            // If they cannot be saved the trade stays and the owner is told how to add them.
                            if (partialsOn && state is com.golddesk.mobile.data.SendState.Confirmed) {
                                val pending = type != "market"
                                val target = if (pending) (answer?.order ?: state.ticket) else (answer?.position ?: answer?.order)
                                val failed: String? = if (target == null) "the broker did not say which trade it opened" else try {
                                    session.client.putTradePartials(target, PartialPointsRequest(PartialLines.toSend(entry, partialRows), partialBreakeven), pending)
                                    session.notifyPartialsChanged()
                                    null
                                } catch (e: kotlinx.coroutines.CancellationException) { throw e }
                                catch (e: com.golddesk.mobile.data.CoreError) { e.detail.ifBlank { e.error }.ifBlank { "the engine refused" } }
                                catch (e: Exception) { e.message ?: "no answer from the engine" }
                                if (failed != null) onError(IllegalStateException(PartialLines.attachFailure(failed)))
                            }
                            if (partialsOn && state is com.golddesk.mobile.data.SendState.Unknown) onError(IllegalStateException(PartialLines.attachFailure("the broker had not confirmed the trade yet")))
                            session.refresh(); if (state.done) onDone()
                        }
                        sending = false
                    }
                }) { Text("Send") }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("Back") } },
        )
    }
}
