package com.golddesk.mobile.ui


import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.clickable
import androidx.compose.ui.platform.testTag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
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
import com.golddesk.mobile.data.Money
import com.golddesk.mobile.data.OrderSize
import com.golddesk.mobile.data.Sizing
import com.golddesk.mobile.data.TicketRuleLine
import com.golddesk.mobile.data.TypedNumber
import com.golddesk.mobile.data.TicketRuleLines
import kotlinx.coroutines.delay
import com.golddesk.mobile.data.QuickTradeDefaults
import kotlinx.coroutines.launch
import java.util.Locale

/** Which side of the price a waiting order has to be on. */
internal fun pendingSideWords(kind: String): String = when (kind) {
    "buy_limit" -> "A buy limit goes below the price now."
    "sell_limit" -> "A sell limit goes above the price now."
    "buy_stop", "buy_stop_limit" -> "A ${kind.replace('_', ' ')} goes above the price now."
    else -> "A ${kind.replace('_', ' ')} goes below the price now."
}

/** Values a chart long-press hands to the ticket. */
data class TicketPrefill(
    val price: Double? = null, val buy: Boolean? = null, val type: String? = null,
    /** The assistant's request: size, stop and target are exactly these, and a field it did not give opens empty, never from the quick-trade defaults. */
    val assistant: Boolean = false,
    val lots: Double? = null, val sl: Double? = null, val tp: Double? = null, val riskPct: Double? = null,
    /** With [assistant]: the stop as a distance, which follows the price. A size worked out for that distance then keeps its risk. */
    val slPips: Double? = null,
)

/** The trader's rule that asks for a stop on this market, or null. Read again each minute, as a rule can start or end. */
@Composable
internal fun rememberStopRule(session: CoreSession, symbol: String): String? {
    var book by remember(session) { mutableStateOf<com.golddesk.mobile.data.RulebookView?>(null) }
    LaunchedEffect(session) {
        while (true) {
            // A failed read keeps the last answer; the engine still checks the rule on the order itself.
            runCatching { session.client.rulebook() }.onSuccess { book = it }
            delay(60_000)
        }
    }
    return com.golddesk.mobile.data.StopRules.forSymbol(book, symbol)
}

/** How long Buy or Sell has to stand still before it can be tapped. */
private const val BUTTONS_SETTLE_MS = 350L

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
    /** Start with the preset stop and target filled in. Off: both start empty. */
    presetStops: Boolean,
    onRiskPctChanged: (Double) -> Unit,
    onDone: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val state = session.state
    // No spec yet means no money per pip: never guess one in dollars. Risk shows as
    // not known and risk sizing waits until the broker has sent the market's details.
    val spec = state?.specs?.get(symbol) ?: OrderSize.undescribed(symbol)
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
    // A size said aloud was chosen now; one saved before typed sizes were refused may not have been chosen at all.
    var lotsSet by remember { mutableStateOf(spoken || defaults.lotsSet) }
    val lotsWere = if (lotsSet) 0.0 else OrderSize.typed(lots).takeIf { OrderSize.mayBeSpoiled(it, state?.specs?.get(symbol)) } ?: 0.0
    val initialEntry = prefill.price ?: if (buy) ask else bid
    var slMode by remember { mutableStateOf(if (prefill.slPips != null) "pips" else if (spoken) "price" else if (defaults.distanceUnit == "pips") "pips" else "price") }
    var sl by remember { mutableStateOf(if (prefill.slPips != null) AssistantModels.num(prefill.slPips) else if (spoken) prefill.sl?.let { AssistantModels.num(it) }.orEmpty() else if (!presetStops) "" else if (defaults.distanceUnit == "pips") defaults.stopDistance.toString()
        else (initialEntry + (if (buy) -1 else 1) * defaults.stopDistance).toString()) }
    var tpMode by remember { mutableStateOf(if (prefill.slPips != null) "pips" else if (spoken) "price" else if (defaults.distanceUnit == "pips") "pips" else "price") }
    var tp by remember { mutableStateOf(if (spoken) prefill.tp?.let { AssistantModels.num(it) }.orEmpty() else if (!presetStops) "" else if (defaults.distanceUnit == "pips" || defaults.targetDistance == 0.0) defaults.targetDistance.toString()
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
        else -> TypedNumber.read(price) ?: 0.0
    }
    val slPrice = if (slMode == "pips") Sizing.stopFromPips(spec, entry, TypedNumber.read(sl) ?: 0.0, buy, true) else (TypedNumber.read(sl) ?: 0.0)
    val tpPrice = if (tpMode == "pips") Sizing.stopFromPips(spec, entry, TypedNumber.read(tp) ?: 0.0, buy, false) else (TypedNumber.read(tp) ?: 0.0)
    val slPips = if (slPrice > 0 && entry > 0) Sizing.pipsBetween(spec, entry, slPrice) else 0.0
    val tpPips = if (tpPrice > 0 && entry > 0) Sizing.pipsBetween(spec, entry, tpPrice) else 0.0
    val requestedLots = OrderSize.typed(lots)
    val budget = when (sizeMode) { "percent" -> equity * (TypedNumber.read(riskPct) ?: 0.0) / 100.0; "cash" -> TypedNumber.read(cashRisk) ?: 0.0; else -> 0.0 }
    // Refused as typed, never moved into the market's range: a price typed here would become the largest order there is.
    val sizeProblem = when {
        !sizeByRisk && lotsWere > 0 -> OrderSize.spoiledWords(lotsWere, spec)
        !sizeByRisk -> OrderSize.problem(requestedLots, spec)
        sizeMode == "percent" && (TypedNumber.read(riskPct) ?: 0.0) > 100 -> "The most you can risk is 100%"
        else -> Sizing.cashProblem(budget, slPips, spec, ccy)
    }
    val volume = when (sizeMode) {
        "percent" -> Sizing.lotsForRisk(equity, TypedNumber.read(riskPct) ?: 0.0, slPips, spec)
        "cash" -> Sizing.lotsForCash(TypedNumber.read(cashRisk) ?: 0.0, slPips, spec)
        else -> if (sizeProblem == null) OrderSize.exact(requestedLots) else 0.0
    }
    val riskCash = Sizing.riskCash(spec, volume, entry, slPrice)
    val rewardCash = if (tpPrice > 0) spec.pipValue(volume) * tpPips else 0.0
    val rr = if (riskCash > 0 && rewardCash > 0) rewardCash / riskCash else 0.0
    val kind = when (type) {
        "limit" -> if (buy) "buy_limit" else "sell_limit"
        "stop_limit" -> if (buy) "buy_stop_limit" else "sell_stop_limit"
        else -> if (buy) "buy_stop" else "sell_stop"
    }
    val limit = TypedNumber.read(limitPrice) ?: 0.0
    val limitOk = type != "stop_limit" || (limit > 0 && if (buy) limit <= entry else limit >= entry)
    val expirySeconds: Long = when (expiry) {
        "day" -> (System.currentTimeMillis() / 1000) + 86_400
        "week" -> (System.currentTimeMillis() / 1000) + 7 * 86_400
        else -> 0L
    }
    // Something typed that is not a price, or a distance that leaves no price, is a mistake and never "none".
    val slTyped = TypedNumber.read(sl)
    val tpTyped = TypedNumber.read(tp)
    val slOk = slTyped != null && (slTyped == 0.0 || slPrice > 0) && (slPrice <= 0 || (if (buy) slPrice < entry && (type != "stop_limit" || slPrice < limit) else slPrice > entry && (type != "stop_limit" || slPrice > limit)))
    val tpOk = tpTyped != null && (tpTyped == 0.0 || tpPrice > 0) && (tpPrice <= 0 || (if (buy) tpPrice > entry && (type != "stop_limit" || tpPrice > limit) else tpPrice < entry && (type != "stop_limit" || tpPrice < limit)))
    val pendingOk = type == "market" || (entry > 0 && when (kind) {
        "buy_limit" -> entry < ask
        "sell_limit" -> entry > bid
        "buy_stop", "buy_stop_limit" -> entry > ask
        else -> entry < bid
    })
    val partialProblem = if (partialsOn) PartialLines.problem(buy, entry, partialRows) else null
    // A stop is asked for by the trader's own rule, by sizing on risk, or by the order type itself.
    val stopRule = rememberStopRule(session, symbol)
    val stopNeeded = when {
        slPrice > 0 || !slOk -> null
        stopRule != null -> com.golddesk.mobile.data.StopRules.ask(stopRule)
        sizeByRisk -> "Add a stop to size by risk, or choose Lots."
        type == "stop_limit" -> "A stop limit order needs a stop."
        else -> null
    }
    val canSend = volume > 0 && sizeProblem == null && stopNeeded == null && slOk && tpOk && pendingOk && limitOk && partialProblem == null && !sending && (state?.engine?.armed == true)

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

    // Why this order is risky or will be refused: beside the button that sends it.
    val notes: @Composable () -> Unit = {
        StopWarningLine(session, symbol, if (slPrice > 0 && entry > 0) kotlin.math.abs(entry - slPrice) else null)
        for (shown in TicketRuleLines.shown(ruleLines)) {
            Text(shown.words, style = MaterialTheme.typography.bodySmall, color = if (shown.blocking) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    // The buttons ride up and down with the keyboard: a tap meant for what was there a moment ago must not be a Buy.
    val keyboard = WindowInsets.ime
    val density = LocalDensity.current
    val buttonsMovedAt = remember { longArrayOf(0L) }
    LaunchedEffect(keyboard, density) { snapshotFlow { keyboard.getBottom(density) }.collect { buttonsMovedAt[0] = android.os.SystemClock.uptimeMillis() } }
    // The boxes scroll; the buttons stay at the foot, clear of the keyboard and the phone's own buttons. The sheet stands
    // on its foot, so a warning coming or going moves the boxes above it and never a button under a finger.
    BoxWithConstraints(Modifier.fillMaxWidth().imePadding()) {
        // Sideways with the keyboard up there is room for a box and the buttons only: the warnings then end the scroll.
        val tight = maxHeight < 320.dp
        val notesMost = maxHeight * 0.3f
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
            Column(Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState()).testTag("ticket-fields"), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(name, style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                    Text(String.format(Locale.UK, "%.${d}f / %.${d}f", bid, ask), style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (state?.engine?.armed != true) Text("The account is disarmed. Arm it on the Account page first.", color = WarnAmber)
                Segments(listOf(true to "▲ Buy", false to "▼ Sell"), buy) { buy = it }
                Segments(listOf("market" to "Now", "limit" to "Limit", "stop" to "Stop", "stop_limit" to "Stop limit"), type) { type = it }
                if (type != "market") {
                    OutlinedTextField(
                        value = price, onValueChange = { price = it },
                        label = { Text(if (type == "stop_limit") "Stop price (arms the order)" else "Entry price") },
                        singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.fillMaxWidth(), isError = price.isNotBlank() && !pendingOk,
                    )
                }
                if (type == "stop_limit") {
                    OutlinedTextField(
                        value = limitPrice, onValueChange = { limitPrice = it },
                        label = { Text("Limit price (placed when the stop is hit)") },
                        singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.fillMaxWidth(), isError = limitPrice.isNotBlank() && !limitOk,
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
                Segments(listOf("lots" to "Lots", "percent" to "Risk %", "cash" to "Risk ${ccy.ifBlank { "money" }}"), sizeMode) { sizeMode = it }
        OutlinedTextField(value = when (sizeMode) { "percent" -> riskPct; "cash" -> cashRisk; else -> if (lotsWere > 0) "" else lots },
                    onValueChange = { when (sizeMode) {
                        "percent" -> { riskPct = it; TypedNumber.read(it)?.takeIf { v -> v > 0 }?.let(onRiskPctChanged) }
                        "cash" -> cashRisk = it
                else -> { lots = it; lotsSet = true }
                    } }, label = { Text(when (sizeMode) { "percent" -> "% of equity"; "cash" -> "Risk (${state?.currency.orEmpty()})"; else -> "Lots" }) },
            singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth(), isError = sizeProblem != null,
            // Under the box, where it is seen: the rest of the words are further down than a short screen shows.
            supportingText = sizeProblem?.let { { Text("$it.") } })
                // Both in the same unit: a stop in pips beside a target in price is hard to read.
                Segments(listOf("pips" to "Stop and target in pips", "price" to "As prices"), slMode) { unit ->
                    if (unit != slMode) sl = if (unit == "pips") (if (slPips > 0) slPips.toString() else "") else if (slPrice > 0) String.format(Locale.UK, "%.${d}f", slPrice) else ""
                    if (unit != tpMode) tp = if (unit == "pips") (if (tpPips > 0) tpPips.toString() else "") else if (tpPrice > 0) String.format(Locale.UK, "%.${d}f", tpPrice) else ""
                    slMode = unit; tpMode = unit
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(value = sl, onValueChange = { text ->
                        sl = text
                        // The target keeps its distance in R of the new stop.
                        lockedRatio?.let { ratio ->
                            val stop = if (slMode == "pips") Sizing.stopFromPips(spec, entry, TypedNumber.read(text) ?: 0.0, buy, true) else (TypedNumber.read(text) ?: 0.0)
                            val pips = if (stop > 0 && entry > 0) Sizing.pipsBetween(spec, entry, stop) else 0.0
                            if (pips > 0) tp = if (tpMode == "pips") String.format(Locale.UK, "%.1f", ratio * pips) else String.format(Locale.UK, "%.${d}f", Sizing.stopFromPips(spec, entry, ratio * pips, buy, false))
                        }
                    }, label = { Text("Stop") }, placeholder = { Text("None") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f), isError = !slOk)
                    OutlinedTextField(value = tp, onValueChange = { tp = it }, label = { Text("Target") }, placeholder = { Text("None") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f), isError = !tpOk)
                }
                // Keep the reward a set multiple of the risk while the stop moves.
                val ratioNow = if (slPips > 0 && tpPips > 0) tpPips / slPips else null
                if (lockedRatio != null || ratioNow != null) FilterChip(
                    selected = lockedRatio != null, enabled = lockedRatio != null || ratioNow != null,
                    onClick = { lockedRatio = if (lockedRatio != null) null else ratioNow },
                    label = { Text(lockedRatio?.let { "✓ Target kept at ${String.format(Locale.UK, "%.1f", it)} × the stop" } ?: "Keep the target at ${String.format(Locale.UK, "%.1f", ratioNow ?: 0.0)} × the stop") },
                )
                OutlinedTextField(
                    value = comment,
                    onValueChange = { comment = it.take(31) },
                    label = { Text("Note (optional)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(
                    buildString {
                        append(if (entry > 0) "Entry ${String.format(Locale.UK, "%.${d}f", entry)}, " else "No entry price yet, ")
                append(if (sizeProblem != null) "no size yet\n$sizeProblem." else OrderSize.words(volume))
                        if (slPrice <= 0) append(if (slOk) "\nNo stop" else "\nThe stop is not a price. Correct it, or clear the box for no stop.") else append("\nStop ${String.format(Locale.UK, "%.${d}f", slPrice)} (${String.format(Locale.UK, "%.1f", slPips)} pips), risk ${if (moneyKnown) Money.format(riskCash, ccy) else "not known yet"}")
                        if (tpPrice > 0) append("\nTarget ${String.format(Locale.UK, "%.${d}f", tpPrice)} (${String.format(Locale.UK, "%.1f", tpPips)} pips), reward ${if (moneyKnown) Money.format(rewardCash, ccy) else "not known yet"}, ${String.format(Locale.UK, "%.1f", rr)} × the risk")
                        stopNeeded?.let { append("\n$it") }
                if (!sizeByRisk && sizeProblem == null && !OrderSize.limitsKnown(spec)) append("\n${OrderSize.NOT_KNOWN}")
                if (volume <= 0 && sizeByRisk && sizeProblem == null && stopNeeded == null) append(if (moneyKnown) "\nEnter how much to risk." else "\nWaiting for the broker's details for this market, so sizing by risk is not ready yet. Enter lots instead.")
                        if (tpPrice <= 0 && !tpOk) append("\nThe target is not a price. Correct it, or clear the box for no target.")
                        if (!slOk && slPrice > 0) append("\nStop must be on the losing side of the entry.")
                        if (!pendingOk && type != "market") append("\n${pendingSideWords(kind)}")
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
                                        label = { Text("Price ${i + 1}") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f))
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
                if (tight) notes()
            }
            if (!tight) Column(Modifier.fillMaxWidth().heightIn(max = notesMost).verticalScroll(rememberScrollState()).testTag("ticket-notes"), verticalArrangement = Arrangement.spacedBy(4.dp)) { notes() }
            Row(Modifier.padding(top = 8.dp, bottom = 12.dp).testTag("ticket-buttons"), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Button(onClick = { if (android.os.SystemClock.uptimeMillis() - buttonsMovedAt[0] > BUTTONS_SETTLE_MS) confirm = true }, enabled = canSend, colors = ButtonDefaults.buttonColors(containerColor = if (buy) ProfitGreen else LossRed), modifier = Modifier.weight(1f).heightIn(min = MinTap)) {
                    Text(if (type == "market") (if (buy) "▲ Buy now" else "▼ Sell now") else (if (buy) "▲ " else "▼ ") + "Place ${kind.replace('_', ' ')}")
                }
                TextButton(onClick = onDone, modifier = Modifier.heightIn(min = MinTap)) { Text("Cancel") }
            }
        }
    }

    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("Confirm ${if (buy) "buy" else "sell"} $name") },
            text = { Text("${OrderSize.words(volume)} ${if (type == "market") "at market" else "${type.replace('_', ' ')} at ${String.format(Locale.UK, "%.${d}f", entry)}"}\n${if (slPrice > 0) "Stop ${String.format(Locale.UK, "%.${d}f", slPrice)}" else "No stop"}${if (tpPrice > 0) ", target ${String.format(Locale.UK, "%.${d}f", tpPrice)}" else ", no target"}${if (slPrice > 0) "\nRisk ${if (moneyKnown) Money.format(riskCash, ccy) else "not known yet"}" else ""}") },
            confirmButton = {
                Button(onClick = {
                    confirm = false
                    // Said before the order goes: on its own afterwards it would be a trade without what was asked for.
                    if (partialsOn && session.paper != null) { onError(IllegalStateException(PaperWords.NO_PARTIALS)); return@Button }
                    sending = true
                    scope.launch {
                        if (!SizeAsk.ok(session, symbol, volume)) { sending = false; return@launch }
                        // One truth for the outcome: confirmed (with the ticket),
                        // refused (with the reason) or not confirmed yet. Never
                        // "sent" for a trade the broker has not taken.
                        val what = "${if (buy) "Buy" else "Sell"} $name ${OrderSize.words(volume)}"
                        // With partials the engine holds the whole of it, so a trade whose partials did not take is said later too.
                        if (partialsOn) {
                            val cmd = if (type == "market") CoreCommands.market(symbol, buy, volume, slPrice, tpPrice, orderComment)
                            else CoreCommands.pending(symbol, kind, volume, entry, slPrice, tpPrice, stopLimit = limit, expiry = expirySeconds, comment = orderComment)
                            val points = kotlinx.serialization.json.Json.encodeToJsonElement(PartialPointsRequest.serializer(), PartialPointsRequest(PartialLines.toSend(entry, partialRows), partialBreakeven)) as kotlinx.serialization.json.JsonObject
                            val sent = runCatching { session.client.placePlan(com.golddesk.mobile.data.OrderPlans.request(listOf(cmd to (riskCash.takeIf { moneyKnown && it > 0 } ?: 0.0)), partials = points)) }
                            sent.exceptionOrNull()?.let { if (it is kotlinx.coroutines.CancellationException) throw it }
                            // An engine from before this has sent nothing, and takes the two steps below.
                            if ((sent.exceptionOrNull() as? com.golddesk.mobile.data.CoreError)?.code != 404) {
                                val a = sent.getOrNull()
                                val failed = sent.exceptionOrNull()?.let { com.golddesk.mobile.data.SendState.of(it) }
                                when {
                                    a?.ok == true -> onInfo("$what: ${com.golddesk.mobile.data.SendState.of(a.results.first()).words()}")
                                    a != null && a.placed > 0 -> onError(IllegalStateException(PartialLines.attachFailure("see what is missing on Home")))
                                    a != null && !a.unknown -> onError(IllegalStateException("$what: refused. ${a.stopped.orEmpty()}"))
                                    else -> onError(IllegalStateException("$what: ${failed?.words() ?: "not confirmed yet. ${a?.stopped.orEmpty()}"}"))
                                }
                                if (a?.ok == true) session.notifyPartialsChanged()
                                session.refresh()
                                sending = false
                                if (a != null && (a.placed > 0 || a.unknown) || failed is com.golddesk.mobile.data.SendState.Unknown) onDone()
                                return@launch
                            }
                        }
                        var answer: com.golddesk.mobile.data.BrokerResult? = null
                        val state = runCatching {
                            val cmd = if (type == "market") CoreCommands.market(symbol, buy, volume, slPrice, tpPrice, orderComment)
                            else CoreCommands.pending(symbol, kind, volume, entry, slPrice, tpPrice, stopLimit = limit, expiry = expirySeconds, comment = orderComment)
                            session.client.placeByHand(cmd, riskCash = riskCash.takeIf { moneyKnown && it > 0 }).also { answer = it }
                        }.fold({ com.golddesk.mobile.data.SendState.of(it) }, { com.golddesk.mobile.data.SendState.of(it) })
                        if (state is com.golddesk.mobile.data.SendState.Refused) onError(IllegalStateException("$what: ${state.words(session.paper != null)}"))
                        else {
                            onInfo("$what: ${state.words(session.paper != null)}")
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
