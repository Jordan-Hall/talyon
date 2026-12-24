package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import com.golddesk.mobile.trading.LevelMath
import com.golddesk.mobile.trading.TradeMath
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import java.util.UUID

/**
 * One trade's manage sheet: stop and target, trailing, breakeven, part-close
 * and close, all in one place.
 *
 * Real time: the header P/L, the live price on the ladder and every readout
 * follow the quotes. A level the trader has not touched follows the broker
 * too (a trailing stop moving shows here); one they have touched stays as
 * they left it until they save or reset it, so nothing jumps under a thumb.
 *
 * Truth: the status line comes from [SendState] only. "Confirmed" appears
 * when the broker answered done, never before; an answer that did not come
 * is "Not confirmed yet" and the same request is checked again.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TradeActionSheet(session: CoreSession, account: MobileAccount, trade: ManagedTrade, mode: String,
                     onDismiss: () -> Unit, onInfo: (String) -> Unit, confirmLabel: String? = null) {
    var view by rememberSaveable(trade.ticket) { mutableStateOf(mode) }
    val live = session.state?.findTrade(trade.ticket, trade.pending)
    val base = live ?: trade
    val spec = session.state?.specs?.get(trade.symbol)
    val quote = session.quotes[trade.symbol]
    val armed = session.state?.engine?.armed == true
    val sameAccount = session.state?.let { MobileAccount.from(it) } == account
    val digits = spec?.digits ?: 2
    val math = LevelMath(base.buy, base.entry, base.volume, spec?.tickSize ?: 0.0, spec?.tickValue ?: 0.0, spec?.pipSize ?: 0.0)
    // The price the trade would close at now: the bid for a buy, the ask for a sell.
    // Once the trade has gone, its figures stay where they were: a closed trade does not keep moving.
    val lastNet = remember(trade.ticket) { doubleArrayOf(trade.net) }
    if (live != null) lastNet[0] = live.net
    val now = if (live == null) 0.0 else quote?.let { if (base.buy) it.bid else it.ask } ?: 0.0
    val pnl = lastNet[0]
    var send by remember(trade.ticket) { mutableStateOf<SendState>(SendState.Idle) }
    // The request in flight or in doubt, kept so "Check again" resends the same one.
    var requestText by rememberSaveable(trade.ticket) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    var checking by remember(trade.ticket) { mutableStateOf(false) }

    /**
     * Send [operation] against the live trade (its current stop and target
     * are the "expected" version, so a change the broker made meanwhile is
     * refused rather than overwritten). An answer in doubt is checked again on
     * its own every few seconds for a minute by resending the SAME request:
     * the engine replays a settled request id, it never places twice.
     */
    fun submit(operation: JsonObject?, onConfirmed: () -> Unit = {}) {
        if (send.busy || checking) return
        val text = requestText ?: operation?.let { base.request(account, "mobile:${UUID.randomUUID()}", it).toString() } ?: return
        val engineOnly = operation?.get("action")?.toString()?.trim('"') == "breakeven_default"
        requestText = text
        send = SendState.Sending
        scope.launch {
            var asked = false
            suspend fun once(): SendState = try {
                val result = session.client.manageTrade(session.client.json.parseToJsonElement(text).jsonObject)
                SendState.of(result).let { if (engineOnly && it is SendState.Confirmed) SendState.Saved("breakeven scheduled for #${base.ticket}") else it }
            } catch (e: CancellationException) { throw e } catch (e: Exception) { SendState.of(e, askedAgain = asked) } finally { asked = true }
            checking = true
            var next = once()
            try {
                var tries = 0
                while (next is SendState.Unknown && tries++ < 15) {
                    send = (next as SendState.Unknown).copy(checking = true)
                    kotlinx.coroutines.delay(4_000)
                    next = once()
                }
            } finally { checking = false }
            send = next
            if (next !is SendState.Unknown) requestText = null
            if (next.done) { runCatching { session.refresh() }; onConfirmed() }
        }
    }
    val pendingCheck = send is SendState.Unknown && !send.busy && requestText != null
    val draft = remember(trade.ticket) { EditDraft() }
    val writable = armed && live != null && sameAccount
    // This sheet closed it: only the answer is left to show.
    val finished = live == null && send.done

    ModalBottomSheet(
        onDismissRequest = { if (!send.busy) onDismiss() },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surface,
        contentColor = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.testTag("trade-action-sheet"),
    ) {
        Column(Modifier.fillMaxWidth().imePadding()) {
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = Space.l),
                verticalArrangement = Arrangement.spacedBy(Space.m)) {
                SheetHeader(base, account, pnl, now, digits)
                if (!trade.pending && !finished && view in listOf("edit", "breakeven", "partial", "close")) {
                    PillChoice(listOf("edit" to "Stop & target", "breakeven" to "Breakeven", "partial" to "Part close", "close" to "Close"),
                        selected = view, enabled = !send.busy && !pendingCheck, onSelect = { view = it; send = SendState.Idle; requestText = null })
                }
                if (!trade.pending && view == "edit" && writable && !send.done && !pendingCheck) {
                    val fast = TradeView.fastActions(base, spec, quote, System.currentTimeMillis(), pnl)
                    // Offered or not is settled when the sheet opens, so nothing that acts at once slides under a finger.
                    val breakevenOffered = remember { fast.breakevenPrice }
                    val profitOffered = remember { fast.takeProfit }
                    if (breakevenOffered != null || profitOffered != null) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            breakevenOffered?.let { offered ->
                                val bePrice = fast.breakevenPrice ?: offered
                                FilledTonalButton(
                                    onClick = {
                                        submit(buildJsonObject { put("action", "breakeven"); put("price", bePrice) }) {
                                            draft.reset()
                                            onInfo("Stop moved to breakeven at ${tradePrice(bePrice, digits)}")
                                        }
                                    },
                                    enabled = !send.busy && fast.breakevenPrice != null,
                                    shape = RoundedCornerShape(Radius.control),
                                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.65f)),
                                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                                    modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("sheet-fast-breakeven"),
                                ) {
                                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                        Text("Set breakeven", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, maxLines = 1)
                                        Text(tradePrice(bePrice, digits), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                                    }
                                }
                            }
                            profitOffered?.let { offered ->
                                val profit = fast.takeProfit ?: offered
                                Button(
                                    onClick = {
                                        submit(buildJsonObject { put("action", "close") }) {
                                            onInfo("Took profit (${Money.format(profit, account.currency, signed = true)})")
                                            onDismiss()
                                        }
                                    },
                                    enabled = !send.busy && fast.takeProfit != null,
                                    shape = RoundedCornerShape(Radius.control),
                                    colors = ButtonDefaults.buttonColors(containerColor = ProfitGreen, contentColor = readableOn(ProfitGreen)),
                                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                                    modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("sheet-fast-take-profit"),
                                ) {
                                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                        Text("Take profit", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, maxLines = 1)
                                        Text(Money.format(profit, account.currency, signed = true), style = MaterialTheme.typography.labelSmall, maxLines = 1)
                                    }
                                }
                            }
                        }
                    }
                }
                if (!finished && (live == null || !sameAccount)) {
                    Text(if (!sameAccount) "The connected account changed. Nothing will be sent from this sheet."
                        else "This trade is no longer open.", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                }
                if (!armed) Text("Trading is off on this phone. Turn it on in Engine to change this trade.",
                    color = WarnAmber, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                when (view) {
                    "edit" -> EditLevels(
                        session, account, base, trade.ticket, math, now, digits, spec, writable, send, pendingCheck, draft,
                        onDraftChanged = { if (!send.busy && send !is SendState.Idle) send = SendState.Idle },
                        onInfo = onInfo,
                    )
                    "breakeven" -> BreakevenPanel(session, base, spec, quote, account, send, pendingCheck, armed && live != null && sameAccount, ::submit, onDismiss, confirmLabel)
                    "partial" -> PartialPanel(base, spec, account, pnl, send, pendingCheck, armed && live != null && sameAccount, ::submit, onDismiss)
                    "close", "cancel" -> if (!finished) CloseFooterless(base, account, pnl, view)
                }
                Spacer(Modifier.height(Space.s))
            }
            // The thumb zone, fixed under the scroll: one primary action.
            if (view == "edit") {
                val operation = draft.operation(base, spec, digits)
                SheetFooter(send, pendingCheck) {
                    if (send.done && !draft.touched) DoneButton(onDismiss)
                    else Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        if (!trade.pending) OutlinedButton(onClick = { view = "close"; send = SendState.Idle; requestText = null },
                            enabled = !send.busy && !pendingCheck, shape = RoundedCornerShape(Radius.control),
                            border = BorderStroke(1.dp, LossRed.copy(alpha = 0.7f)),
                            colors = ButtonDefaults.outlinedButtonColors(contentColor = LossRed),
                            modifier = Modifier.heightIn(min = MinTap).testTag("trade-close")) { Text("Close trade", fontWeight = FontWeight.SemiBold) }
                        Button(
                            onClick = { submit(operation.getOrNull()) { draft.reset() } },
                            enabled = !send.busy && (pendingCheck || writable && draft.touched && operation.isSuccess),
                            shape = RoundedCornerShape(Radius.control),
                            modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("trade-confirm"),
                        ) {
                            Text(when { send.busy -> "Sending\u2026"; pendingCheck -> "Check again"; base.pending -> "Save order"; else -> "Save changes" },
                                fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }
            if (view == "close" || view == "cancel") {
                SheetFooter(send, pendingCheck) {
                    if (send.done) DoneButton(onDismiss)
                    else FooterButtons(
                        secondary = "Keep it" to { onDismiss() },
                        primary = when {
                            pendingCheck -> "Check again"
                            view == "close" -> confirmLabel ?: "Close ${TradeMath.format(base.volume)} lots at market"
                            else -> "Cancel this order"
                        },
                        destructive = !pendingCheck,
                        enabled = !send.busy && (pendingCheck || armed && live != null && sameAccount),
                    ) { submit(buildJsonObject { put("action", view) }) }
                }
            }
        }
    }
}

/** ▲ Buy BTCUSD · 2.02 lots, and the live P/L big on the right. */
@Composable
private fun SheetHeader(t: ManagedTrade, account: MobileAccount, pnl: Double, now: Double, digits: Int) {
    Row(Modifier.fillMaxWidth().padding(top = Space.xs), verticalAlignment = Alignment.Top) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                DirectionTag(t.buy, t.direction)
                Text(marketName(t.symbol), style = MaterialTheme.typography.titleLarge, maxLines = 1)
            }
            Text("${TradeMath.format(t.volume)} lots · entry ${tradeNumber(t.entry, digits)}",
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text("#${t.ticket} · ${account.currency} ${account.login}", style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (!t.pending) Column(horizontalAlignment = Alignment.End) {
            MoneyText(pnl, account.currency, big = true, modifier = Modifier.testTag("sheet-pnl"))
            if (now > 0) Text("Now ${tradeNumber(now, digits)}", style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** Stop and target (and entry, for a pending order), the ladder, the two figures, trailing. */
@Composable
private fun EditLevels(
    session: CoreSession, account: MobileAccount, base: ManagedTrade, ticket: Long, math: LevelMath, now: Double, digits: Int,
    spec: CoreSpec?, writable: Boolean, send: SendState, pendingCheck: Boolean, draft: EditDraft,
    onDraftChanged: () -> Unit, onInfo: (String) -> Unit,
) {
    var slText by draft::sl
    var tpText by draft::tp
    var entryText by draft::entry
    var removeSl by draft::removeSl
    var removeTp by draft::removeTp
    val sl = draft.slShown(base, digits)
    val tp = draft.tpShown(base, digits)
    val entry = draft.entryShown(base, digits)
    val slValue = sl.replace(',', '.').toDoubleOrNull()?.takeIf { !removeSl } ?: 0.0
    val tpValue = tp.replace(',', '.').toDoubleOrNull()?.takeIf { !removeTp } ?: 0.0
    val entryValue = entry.replace(',', '.').toDoubleOrNull() ?: base.entry
    val m = if (base.pending) math.copy(entry = entryValue) else math
    val touched = draft.touched
    val operation = draft.operation(base, spec, digits)
    val busy = send.busy || pendingCheck
    val editable = writable && !busy
    fun step(current: Double, dir: Int, fallbackFromEntry: Double): String {
        val from = if (current > 0) current else fallbackFromEntry
        return tradeNumber(m.snap(from + dir * m.step()), digits)
    }
    fun setSl(v: String) { slText = v; if (v.isNotBlank()) removeSl = false; onDraftChanged() }
    fun setTp(v: String) { tpText = v; if (v.isNotBlank()) removeTp = false; onDraftChanged() }
    fun setEntry(v: String) { entryText = v; onDraftChanged() }

    LevelLadder(base.buy, m.entry, now, slValue, tpValue, digits, editable,
        onStop = { setSl(tradeNumber(m.snap(it), digits)) }, onTarget = { setTp(tradeNumber(m.snap(it), digits)) })

    if (base.pending) LevelField("Entry", entry, ::setEntry, { setEntry(step(entryValue, it, base.entry)) },
        readout = if (now > 0) LevelMath.pipsWords(abs((entryValue - now) / (spec?.pipSize ?: 1.0))).removePrefix("+") + " from price" else "",
        readoutColour = MaterialTheme.colorScheme.onSurfaceVariant, enabled = editable, tag = "level-entry")

    val stopMoney = if (slValue > 0) m.money(slValue) else 0.0
    LevelField("Stop", if (removeSl) "None" else sl, ::setSl, { setSl(step(slValue, it, m.priceAtPips(-20.0))) },
        readout = if (slValue > 0) "${LevelMath.pipsWords(m.pips(slValue))} · ${Money.format(stopMoney, account.currency, signed = true)}" else "No stop",
        readoutColour = if (slValue > 0 && stopMoney >= 0) ProfitGreen else LossRed, enabled = editable && !removeSl, tag = "level-stop")
    val gain = if (tpValue > 0) m.money(tpValue) else 0.0
    LevelField("Target", if (removeTp) "None" else tp, ::setTp, { setTp(step(tpValue, it, m.priceAtPips(40.0))) },
        readout = if (tpValue > 0) "${LevelMath.pipsWords(m.pips(tpValue))} · ${LevelMath.rWords(m.r(tpValue, slValue))}" else "No target",
        readoutColour = if (tpValue > 0) ProfitGreen else MaterialTheme.colorScheme.onSurfaceVariant, enabled = editable && !removeTp, tag = "level-target")
    if (base.pending) {
        SwitchLine("No stop", "The order is placed without a stop.", removeSl, editable) { removeSl = it; onDraftChanged() }
        SwitchLine("No target", "The order is placed without a target.", removeTp, editable) { removeTp = it; onDraftChanged() }
    }

    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        val lockedIn = slValue > 0 && stopMoney >= 0
        FigureTile(if (lockedIn) "Locked in at stop" else "Loss if stop hit",
            if (slValue > 0) "${Money.format(stopMoney, account.currency, signed = true)}" else "Unlimited",
            if (lockedIn) ProfitGreen else LossRed,
            if (slValue > 0) LevelMath.pipsWords(m.pips(slValue)) else "No stop set", Modifier.weight(1f))
        FigureTile("Gain at target", if (tpValue > 0) "${Money.format(gain, account.currency, signed = true)}" else "—",
            if (tpValue > 0) ProfitGreen else MaterialTheme.colorScheme.onSurfaceVariant,
            if (tpValue > 0) "${LevelMath.pipsWords(m.pips(tpValue))} · ${LevelMath.rWords(m.r(tpValue, slValue))}" else "No target set",
            Modifier.weight(1f))
    }

    if (!base.pending) {
        var trailOpen by rememberSaveable(ticket) { mutableStateOf(false) }
        TradeTrailingSection(session, ticket, hasStop = base.sl > 0, open = trailOpen, onToggle = { trailOpen = !trailOpen }, onInfo = onInfo)
        var revOpen by rememberSaveable(ticket) { mutableStateOf(false) }
        TradeReversalGuardSection(session, ticket, open = revOpen, onToggle = { revOpen = !revOpen }, onInfo = onInfo)
    }

    if (touched && operation.isFailure && !busy) Text(operation.exceptionOrNull()?.message.orEmpty(),
        color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
    if (touched && !busy) TextButton(onClick = draft::reset, modifier = Modifier.heightIn(min = MinTap).testTag("trade-reset")) {
        Text("Reset to the broker's values")
    }
}

/**
 * The stop, target and entry the trader is typing. null = untouched: the
 * field shows the broker's live value, so a trailing stop moving shows; a
 * touched field stays as typed until saved or reset.
 */
internal class EditDraft {
    var sl by mutableStateOf<String?>(null)
    var tp by mutableStateOf<String?>(null)
    var entry by mutableStateOf<String?>(null)
    var removeSl by mutableStateOf(false)
    var removeTp by mutableStateOf(false)
    val touched: Boolean get() = sl != null || tp != null || entry != null || removeSl || removeTp
    fun reset() { sl = null; tp = null; entry = null; removeSl = false; removeTp = false }
    private fun fmt(v: Double, digits: Int) = if (v > 0) tradeNumber(v, digits) else ""
    fun slShown(base: ManagedTrade, digits: Int) = sl ?: fmt(base.sl, digits)
    fun tpShown(base: ManagedTrade, digits: Int) = tp ?: fmt(base.tp, digits)
    fun entryShown(base: ManagedTrade, digits: Int) = entry ?: fmt(base.entry, digits)
    fun operation(base: ManagedTrade, spec: CoreSpec?, digits: Int): Result<JsonObject> = runCatching {
        val limits = spec?.tradeLimits()
        require(limits != null && TradeMath.valid(limits)) { "Waiting for the broker's price details" }
        base.editOperation(slShown(base, digits), tpShown(base, digits), entryShown(base, digits), removeSl, removeTp, limits.tick)
    }
}

@Composable
private fun BreakevenPanel(session: CoreSession, base: ManagedTrade, spec: CoreSpec?, quote: CoreTick?, account: MobileAccount,
                           send: SendState, pendingCheck: Boolean, writable: Boolean, onSubmit: (JsonObject?, () -> Unit) -> Unit, onDismiss: () -> Unit, confirmLabel: String? = null) {
    var timing by rememberSaveable(base.ticket) { mutableStateOf("now") }
    var rule by remember(base.ticket) { mutableStateOf<BreakevenRule?>(null) }
    var scheduled by remember(base.ticket) { mutableStateOf<BreakevenRule?>(null) }
    var problem by remember(base.ticket) { mutableStateOf<String?>(null) }
    LaunchedEffect(base.ticket) {
        try {
            val settings = session.client.settings()
            rule = (settings.rules[base.symbol] ?: settings.defaultRules).breakeven
            val status = session.client.scheduledBreakeven(base.ticket)["rule"]
            scheduled = status?.takeUnless { it == JsonNull }?.let { session.client.json.decodeFromJsonElement(BreakevenRule.serializer(), it) }
        } catch (e: CancellationException) { throw e } catch (e: Exception) {
            problem = if ((e as? com.golddesk.mobile.data.CoreError)?.error == "not_on_paper") "Breakeven at a trigger isn't on paper accounts yet. Move now works."
                else "Scheduled breakeven unavailable: ${e.message}"
        }
    }
    val digits = spec?.digits ?: 2
    val limits = spec?.tradeLimits()
    val be = limits?.let { TradeMath.breakeven(base.buy, base.entry, base.sl, quote?.bid ?: 0.0, quote?.ask ?: 0.0, it) }
    val busy = send.busy || pendingCheck
    PillChoice(listOf("now" to "Move now", "default" to "At my trigger"), timing, !busy, onSelect = { timing = it })
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        FigureTile("Stop now", tradePrice(base.sl, digits), MaterialTheme.colorScheme.onSurface, "Target ${tradePrice(base.tp, digits)}", Modifier.weight(1f))
        if (timing == "now") FigureTile("New stop", be?.price?.takeIf { be.available }?.let { tradeNumber(it, digits) } ?: "Not yet",
            MaterialTheme.colorScheme.onSurface, "at entry", Modifier.weight(1f))
        else FigureTile("Trigger", rule?.let { "${tradeNumber(it.trigger.value)} ${if (it.trigger.unit == "cash") account.currency else "pips"}" } ?: "…",
            MaterialTheme.colorScheme.onSurface, rule?.let { "locks ${tradeNumber(it.lockPips)} pips" } ?: "", Modifier.weight(1f))
    }
    if (timing == "now" && be != null && !be.available) Hint(be.explanation)
    scheduled?.let { Hint("Already scheduled at ${tradeNumber(it.trigger.value)} ${if (it.trigger.unit == "cash") account.currency else "pips"}.") }
    problem?.let { Hint(it) }
    SendStatusLine(send)
    val op = runCatching {
        buildJsonObject {
            if (timing == "default") {
                val r = requireNotNull(rule) { "Waiting for your trigger" }
                put("action", "breakeven_default")
                put("trigger", session.client.json.encodeToJsonElement(Trigger.serializer(), r.trigger))
                put("lock_pips", r.lockPips)
            } else {
                require(be?.available == true) { be?.explanation ?: "Waiting for the broker's price details" }
                put("action", "breakeven"); put("price", be!!.price)
            }
        }
    }
    if (send.done) DoneButton(onDismiss)
    else PrimaryWide(when { send.busy -> "Sending…"; pendingCheck -> "Check again"; timing == "default" -> "Schedule breakeven"; else -> confirmLabel ?: "Move stop now" },
        enabled = !send.busy && (pendingCheck || writable && op.isSuccess)) { onSubmit(op.getOrNull()) {} }
}

@Composable
private fun PartialPanel(base: ManagedTrade, spec: CoreSpec?, account: MobileAccount, pnl: Double, send: SendState, pendingCheck: Boolean,
                         writable: Boolean, onSubmit: (JsonObject?, () -> Unit) -> Unit, onDismiss: () -> Unit) {
    val limits = spec?.tradeLimits()
    var lots by rememberSaveable(base.ticket) { mutableStateOf(limits?.let { (TradeMath.fraction(base.volume, 50, it)
        ?: runCatching { TradeMath.split(base.volume, it.minimum, it) }.getOrNull())?.close }?.let { TradeMath.format(it) } ?: "") }
    val busy = send.busy || pendingCheck
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        listOf(25, 50, 75).forEach { percent ->
            val split = limits?.let { TradeMath.fraction(base.volume, percent, it) }
            OutlinedButton(onClick = { lots = TradeMath.format(split!!.close) }, enabled = !busy && split != null,
                shape = RoundedCornerShape(Radius.control), modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("$percent%") }
        }
    }
    LevelField("Lots to close", lots, { lots = it }, { dir ->
        val step = limits?.step ?: 0.01
        val v = (lots.toDoubleOrNull() ?: 0.0) + dir * step
        lots = TradeMath.format(java.math.BigDecimal.valueOf(v.coerceAtLeast(step)).setScale(8, java.math.RoundingMode.HALF_UP).stripTrailingZeros().toDouble())
    }, readout = "of ${TradeMath.format(base.volume)}", readoutColour = MaterialTheme.colorScheme.onSurfaceVariant, enabled = !busy, tag = "partial-lots")
    val split = limits?.let { runCatching { TradeMath.split(base.volume, TradeMath.parse(lots), it) }.getOrNull() }
    if (split != null) Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        val part = pnl * split.close / base.volume
        FigureTile("Takes now", "${Money.format(part, account.currency, signed = true)}", if (part >= 0) ProfitGreen else LossRed,
            "${tradeNumber(split.actualPercent, 0)}% of the trade", Modifier.weight(1f))
        FigureTile("Left open", "${TradeMath.format(split.remaining)} lots", MaterialTheme.colorScheme.onSurface, "keeps its stop and target", Modifier.weight(1f))
    }
    SendStatusLine(send)
    val op = runCatching {
        requireNotNull(limits) { "Waiting for the broker's lot sizes" }
        buildJsonObject { put("action", "partial"); put("volume", TradeMath.split(base.volume, TradeMath.parse(lots), limits).close) }
    }
    if (send.done) DoneButton(onDismiss)
    else PrimaryWide(when { send.busy -> "Sending…"; pendingCheck -> "Check again"; else -> "Confirm partial close" },
        enabled = !send.busy && (pendingCheck || writable && op.isSuccess)) { onSubmit(op.getOrNull()) {} }
}

/** What closing or cancelling does; its buttons sit in the sheet's footer. */
@Composable
private fun CloseFooterless(base: ManagedTrade, account: MobileAccount, pnl: Double, view: String) {
    if (view == "close") {
        FigureTile("You take", "${Money.format(pnl, account.currency, signed = true)}", if (pnl >= 0) ProfitGreen else LossRed,
            "all ${TradeMath.format(base.volume)} lots at market · final price may differ", Modifier.fillMaxWidth())
    } else Text("Cancels this unfilled order only. If it fills first, it stays open as a trade.", style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun SheetFooter(send: SendState, pendingCheck: Boolean, content: @Composable ColumnScope.() -> Unit) {
    HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.6f))
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        SendStatusLine(send)
        content()
    }
}

@Composable
private fun FooterButtons(secondary: Pair<String, () -> Unit>, primary: String, destructive: Boolean, enabled: Boolean, onPrimary: () -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedButton(onClick = secondary.second, shape = RoundedCornerShape(Radius.control), modifier = Modifier.heightIn(min = MinTap)) { Text(secondary.first) }
        Button(onClick = onPrimary, enabled = enabled, shape = RoundedCornerShape(Radius.control),
            colors = if (destructive) ButtonDefaults.buttonColors(containerColor = LossRed, contentColor = readableOn(LossRed)) else ButtonDefaults.buttonColors(),
            modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("trade-confirm")) { Text(primary, fontWeight = FontWeight.SemiBold, maxLines = 1) }
    }
}

@Composable
private fun PrimaryWide(label: String, enabled: Boolean, onClick: () -> Unit) {
    Button(onClick = onClick, enabled = enabled, shape = RoundedCornerShape(Radius.control),
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("trade-confirm")) { Text(label, fontWeight = FontWeight.SemiBold) }
}

@Composable
private fun DoneButton(onDismiss: () -> Unit, modifier: Modifier = Modifier.fillMaxWidth()) {
    Button(onClick = onDismiss, shape = RoundedCornerShape(Radius.control), modifier = modifier.heightIn(min = MinTap).testTag("trade-done")) {
        Text("Done", fontWeight = FontWeight.SemiBold)
    }
}

private fun abs(v: Double) = kotlin.math.abs(v)
