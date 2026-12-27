package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.ChannelRules
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.ManagedTrade
import com.golddesk.mobile.data.tradeLimits
import com.golddesk.mobile.trading.TradeMath

/** What the desk is doing with a trade that came from a signal. */
data class DeskPlan(
    val channel: String,
    val targets: List<Double> = emptyList(),
    val riskFree: Boolean = false,
    val rules: ChannelRules? = null,
)

/** "▲ Buy" / "▼ Sell limit": direction by shape and word, then colour. */
@Composable
fun DirectionTag(buy: Boolean, direction: String, modifier: Modifier = Modifier) {
    val c = if (buy) ProfitGreen else LossRed
    Surface(modifier, shape = RoundedCornerShape(Radius.chip), color = c.copy(alpha = 0.14f), border = BorderStroke(1.dp, c.copy(alpha = 0.6f))) {
        Text(
            (if (buy) Glyph.UP else Glyph.DOWN) + " " + direction.replace('_', ' ').replaceFirstChar { it.uppercase() },
            Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
            style = MaterialTheme.typography.labelLarge, color = c, fontWeight = FontWeight.SemiBold, maxLines = 1,
        )
    }
}

/** Money with its sign, an arrow and its colour: three cues for one fact. */
@Composable
fun MoneyText(value: Double, currency: String, big: Boolean = true, modifier: Modifier = Modifier) {
    val c = when { value > 0.004 -> ProfitGreen; value < -0.004 -> LossRed; else -> MaterialTheme.colorScheme.onSurface }
    Text(
        Money.words(value, currency),
        modifier,
        style = if (big) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleSmall,
        color = c, fontWeight = FontWeight.SemiBold, maxLines = 1,
    )
}

/**
 * One open position or pending order: what it is, how it is doing in money
 * and pips, where its stop and target sit against price, what the desk will
 * do next, and the four things you do to a moving trade -- each one opening
 * the confirming sheet, never acting on a single tap.
 */
@Composable
internal fun TradeCard(
    trade: ManagedTrade,
    spec: CoreSpec?,
    quote: CoreTick?,
    now: Long,
    currency: String,
    writable: Boolean,
    onAction: (String) -> Unit,
    symbolLabel: String = trade.symbol,
    plan: DeskPlan? = null,
    lockedReason: String? = null,
    /** Open with its actions showing (the only trade on the list). Otherwise a tap opens them. */
    startExpanded: Boolean = false,
    onFastAction: ((String) -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    var expanded by rememberSaveable(trade.ticket, startExpanded) { mutableStateOf(startExpanded) }
    val digits = spec?.digits ?: 2
    val pip = spec?.pipSize ?: 0.0
    val fresh = quote != null && TradeMath.fresh(now, quote.timeMs, 60_000)
    val current = quote?.let { if (trade.buy) it.bid else it.ask }?.takeIf { it > 0 } ?: 0.0
    val movePips = if (trade.pending) null else TradeView.pips(trade.buy, trade.entry, current, pip)
    val liveNet = liveNet(trade, spec, quote, now)
    val noStop = trade.sl <= 0
    val be = spec?.let { TradeMath.breakeven(trade.buy, trade.entry, trade.sl, quote?.bid ?: 0.0, quote?.ask ?: 0.0, it.tradeLimits()) }
    val partial = spec?.let { runCatching { TradeMath.split(trade.volume, it.volumeMin, it.tradeLimits()) }.getOrNull() }
    val border = if (noStop && !trade.pending) BorderStroke(1.5.dp, WarnAmber) else BorderStroke(1.dp, scheme.outline)
    Surface(
        onClick = { expanded = !expanded },
        modifier = Modifier.fillMaxWidth().testTag("trade-${trade.ticket}"),
        shape = RoundedCornerShape(Radius.card), color = scheme.surface,
        border = if (expanded && !noStop) BorderStroke(1.dp, scheme.primary.copy(alpha = 0.55f)) else border,
    ) {
        // Compact, like a positions panel: identity and result, the levels on one bar, one line of money.
        Column(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        DirectionTag(trade.buy, trade.direction)
                        Text(marketName(symbolLabel), style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Text(
                        listOfNotNull("${TradeMath.format(trade.volume)} lots", symbolLabel.takeIf { it != marketName(it) }, "#${trade.ticket}".takeIf { trade.ticket != 0L }).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    // The price this card works from, so it can be checked against the broker's own app.
                    if (!trade.pending && current > 0) Text(
                        "${tradePrice(trade.entry, digits)} → ${tradePrice(current, digits)}",
                        Modifier.testTag("prices-${trade.ticket}"),
                        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1,
                    )
                }
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    val unit = moveUnit(trade.symbol)
                    if (trade.pending) {
                        Text(tradePrice(trade.entry, digits), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                        Text(
                            if (current > 0) "waiting · ${formatMove(TradeView.pips(!trade.buy, trade.entry, current, pip), unit)} away" else "waiting to fill",
                            style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant,
                        )
                    } else {
                        MoneyText(liveNet ?: trade.net, currency)
                        Text(
                            if (fresh) formatMove(movePips, unit) else TradeCardWords.lastPrice(quote?.timeMs ?: 0, now),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (fresh) scheme.onSurfaceVariant else WarnAmber,
                        )
                        TradeCardWords.split(liveNet ?: trade.net, trade.swapAndCommission)?.let {
                            Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1)
                        }
                    }
                }
            }

            // The levels on one bar going across; the full rail is in the manage sheet.
            val levels = tradeLevels(trade, spec, plan, currency)
            val locked = if (!trade.pending && (TradeView.pips(trade.buy, trade.entry, trade.sl, pip) ?: 0.0) > 0.05) trade.sl else 0.0
            LevelBar(levels, now = current, entry = trade.entry, buy = trade.buy, locked = locked)
            val from = if (trade.pending) trade.entry else (current.takeIf { it > 0 } ?: trade.entry)
            val next = levels.filter { it.kind == Rail.Kind.TARGET && (it.price - from) * (if (trade.buy) 1 else -1) > 0 }
                .minByOrNull { kotlin.math.abs(it.price - from) }
            val severalTargets = levels.count { it.kind == Rail.Kind.TARGET } > 1
            fun ending(label: String, price: Double) = TradeCardWords.ending(
                label, TradeView.cashAt(trade.buy, trade.entry, price, trade.volume, spec)?.plus(trade.swapAndCommission), currency,
                tradePrice(price, digits), TradeView.pips(true, from, price, pip), moveUnit(trade.symbol), fromEntry = trade.pending)
            Endings(
                stop = if (trade.sl > 0) ending(if (trade.pending) "If it fills, then stops" else "If the stop hits", trade.sl) else null,
                target = next?.let {
                    ending(when { severalTargets -> "If all closes at ${it.name}"; trade.pending -> "If it reaches target"; else -> "If the target hits" }, it.price)
                },
                noTarget = if (levels.any { it.kind == Rail.Kind.TARGET }) "Past the targets" else "No target",
                explain = expanded && !trade.pending,
                swapCounted = kotlin.math.abs(trade.swapAndCommission) >= 0.005,
            )
            if (!expanded) return@Column

            DeskLine(trade, plan, current, pip, digits)

            lockedReason?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant) }
            if (trade.pending) {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    ActionButton("Edit order", Modifier.weight(1f), enabled = writable, tag = "edit-${trade.ticket}") { onAction("edit") }
                    ActionButton("Cancel order", Modifier.weight(1f), enabled = writable, danger = true, tag = "cancel-${trade.ticket}") { onAction("cancel") }
                }
                // Partial points can be set before it fills; they start the moment it does.
                if (partial != null) TextButton(onClick = { onAction("partials") }, enabled = writable, modifier = Modifier.heightIn(min = MinTap)) { Text("Take partials when it fills…") }
            } else {
                var managing by rememberSaveable(trade.ticket) { mutableStateOf(false) }
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    ActionButton(if (noStop) "Set stop" else "Manage", Modifier.weight(1f), enabled = writable, tag = "manage-${trade.ticket}") {
                        if (noStop) onAction("edit") else managing = true
                    }
                    ActionButton("Close…", Modifier.weight(1f), enabled = writable, danger = true, tag = "close-${trade.ticket}") { onAction("close") }
                }
                val fast = TradeView.fastActions(trade, spec, quote, now, liveNet ?: trade.net)
                if (managing) ManageSheet(
                    rail = { LevelRail(tradeLevels(trade, spec, plan, currency), now = current, entry = trade.entry, buy = trade.buy, digits = digits,
                        locked = if ((TradeView.pips(trade.buy, trade.entry, trade.sl, pip) ?: 0.0) > 0.05) trade.sl else 0.0,
                        nowDetail = if (fresh) TradeView.pipText(movePips) else "not live") },
                    title = "Manage ${marketName(symbolLabel)} ${if (trade.buy) "buy" else "sell"}",
                    lots = "${TradeMath.format(trade.volume)} lots",
                    rows = buildList {
                        add(ManageRow("edit", "Move stop", if (noStop) "No stop yet" else stopWords(TradeView.pips(trade.buy, trade.entry, trade.sl, pip),
                            TradeView.cashAt(trade.buy, trade.entry, trade.sl, trade.volume, spec)).replace(LINE_BREAK, " · ")))
                        // Breakeven sheet stays available for scheduling a trigger or reviewing the stop.
                        add(ManageRow("breakeven", if (fast.breakevenPrice != null) "Breakeven options" else "Breakeven",
                            if (fast.breakevenPrice != null) "Move to ${tradePrice(fast.breakevenPrice, digits)} or schedule trigger"
                            else be?.explanation ?: "Schedule breakeven at your trigger"))
                        add(ManageRow("partial", "Partial", if (partial != null) "Close part of it now" else "Too small to split", enabled = partial != null))
                        add(ManageRow("partials", "Take partials by itself", if (partial != null) "Set prices where part of it closes on its own" else "Too small to split", enabled = partial != null))
                    },
                    closeLabel = if (current > 0) "Close at ${tradePrice(current, digits)}" + (liveNet?.let { " · ${signed(it)}" } ?: "") else "Close",
                    fastBreakevenPrice = fast.breakevenPrice,
                    fastTakeProfit = fast.takeProfit,
                    currency = currency,
                    digits = digits,
                    onFastBreakeven = if (onFastAction != null && fast.breakevenPrice != null) ({ managing = false; onFastAction("fast_breakeven") }) else null,
                    onFastTakeProfit = if (onFastAction != null && fast.takeProfit != null) ({ managing = false; onFastAction("fast_take_profit") }) else null,
                    onPick = { managing = false; onAction(it) },
                    onDismiss = { managing = false },
                )
            }
        }
    }
}

/** Words on a trade's card that are tested without Compose. */
internal object TradeCardWords {
    /**
     * When the price on the card arrived, once it has stopped moving: a closed
     * market and a lost connection both leave an old price on screen.
     */
    fun lastPrice(quoteMs: Long, nowMs: Long, zone: java.util.TimeZone = java.util.TimeZone.getDefault()): String {
        if (quoteMs <= 0) return "No price yet"
        val age = nowMs - quoteMs
        val pattern = when {
            age < 20 * 3_600_000L -> "HH:mm"
            age < 6 * 86_400_000L -> "EEE HH:mm"
            else -> "d MMM HH:mm"
        }
        return "Last price " + java.text.SimpleDateFormat(pattern, java.util.Locale.UK).apply { timeZone = zone }.format(java.util.Date(quoteMs))
    }

    /**
     * What the trade comes to in all if it ends at one level: "−$2.42 loss",
     * "161.515 · 34.8 pips away". [move] is the signed distance to the level.
     */
    fun ending(label: String, total: Double?, currency: String, price: String, move: Double?, unit: String, fromEntry: Boolean = false): Ending {
        val gain = when { total == null -> null; total > 0.004 -> true; total < -0.004 -> false; else -> null }
        val money = when {
            total == null -> "—"
            gain == null -> "No gain or loss"
            else -> com.golddesk.mobile.data.Money.format(total, currency, signed = true) + if (gain) " profit" else " loss"
        }
        val away = move?.let { formatMove(kotlin.math.abs(it), unit).removePrefix("+") + if (fromEntry) " from entry" else " away" }
        return Ending(label, money, gain, listOfNotNull(price, away).joinToString(" · "))
    }

    /** MetaTrader's row leaves the swap out and its total counts it, so both parts are shown. Null when there is none. */
    fun split(net: Double, swapAndFees: Double): String? =
        if (kotlin.math.abs(swapAndFees) < 0.005) null else "Price ${signed(net - swapAndFees)} · swap ${signed(swapAndFees)}"
}

/** One way a trade can end: what it would come to in all, and how far off it is. */
internal data class Ending(val label: String, val money: String, val gain: Boolean?, val detail: String)

/**
 * The two ways the trade can end, side by side and worded alike, so neither
 * reads as what will happen.
 */
@Composable
private fun Endings(stop: Ending?, target: Ending?, noStop: String = "No stop", noTarget: String, explain: Boolean, swapCounted: Boolean) {
    val scheme = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.m)) {
        listOf(stop to noStop, target to noTarget).forEachIndexed { i, (end, none) ->
            Column(Modifier.weight(1f), horizontalAlignment = if (i == 0) Alignment.Start else Alignment.End) {
                if (end == null) Text(none, style = MaterialTheme.typography.labelMedium, color = if (i == 0) WarnAmber else scheme.onSurfaceVariant)
                else {
                    Text(end.label, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(end.money, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, maxLines = 1,
                        color = when (end.gain) { true -> ProfitGreen; false -> LossRed; null -> scheme.onSurface })
                    Text(end.detail, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
    if (explain && (stop != null || target != null)) Text(
        "Price can go either way." + (if (swapCounted) " Totals count the swap so far." else "") + if (stop != null) " A fast market can close past the stop." else "",
        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant,
    )
}

/** One row of the manage sheet: an action the card can take now. */
internal data class ManageRow(val action: String, val title: String, val detail: String, val enabled: Boolean = true)

/** Moving a trade's stop, breakeven and partial: fast one-tap BE/take-profit at top when available, then full options. */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
internal fun ManageSheet(
    title: String,
    lots: String,
    rows: List<ManageRow>,
    closeLabel: String,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
    rail: (@Composable () -> Unit)? = null,
    fastBreakevenPrice: Double? = null,
    fastTakeProfit: Double? = null,
    currency: String = "",
    digits: Int = 2,
    onFastBreakeven: (() -> Unit)? = null,
    onFastTakeProfit: (() -> Unit)? = null,
) {
    val sheet = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true)
    // Whether the one-tap row is here is settled when the sheet opens. Were it to come and go
    // with the price, the rows would move and a tap on "Move stop" could land on a button that acts at once.
    val breakevenOffered = remember { fastBreakevenPrice.takeIf { onFastBreakeven != null } }
    val profitOffered = remember { fastTakeProfit.takeIf { onFastTakeProfit != null } }
    val settled = sheet.currentValue == androidx.compose.material3.SheetValue.Expanded &&
        sheet.targetValue == androidx.compose.material3.SheetValue.Expanded
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
                Text(lots, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // The sheet has the room the list does not: every level upright with its money.
            rail?.invoke()
            if (breakevenOffered != null || profitOffered != null) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (breakevenOffered != null) {
                        FilledTonalButton(
                            onClick = { onFastBreakeven?.invoke() },
                            enabled = settled && onFastBreakeven != null,
                            shape = RoundedCornerShape(Radius.control),
                            border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.65f)),
                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
                            modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("manage-fast-breakeven"),
                        ) {
                            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                Text("Set breakeven", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, maxLines = 1)
                                Text(tradePrice(fastBreakevenPrice ?: breakevenOffered, digits), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                            }
                        }
                    }
                    if (profitOffered != null) {
                        Button(
                            onClick = { onFastTakeProfit?.invoke() },
                            enabled = settled && onFastTakeProfit != null,
                            shape = RoundedCornerShape(Radius.control),
                            colors = ButtonDefaults.buttonColors(containerColor = ProfitGreen, contentColor = readableOn(ProfitGreen)),
                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
                            modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag("manage-fast-take-profit"),
                        ) {
                            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                Text("Take profit", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, maxLines = 1)
                                Text(Money.format(fastTakeProfit ?: profitOffered, currency, signed = true), style = MaterialTheme.typography.labelSmall, maxLines = 1)
                            }
                        }
                    }
                }
            }
            for (r in rows) {
                Surface(onClick = { onPick(r.action) }, enabled = r.enabled, shape = RoundedCornerShape(Radius.control),
                    color = MaterialTheme.colorScheme.surfaceVariant, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("manage-${r.action}")) {
                    Row(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(r.title, style = MaterialTheme.typography.titleSmall,
                                color = if (r.enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(r.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        if (r.enabled) Text("›", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
                    }
                }
            }
            if (profitOffered == null) {
                ActionButton(closeLabel, Modifier.fillMaxWidth(), enabled = true, danger = true, tag = "manage-close") { onPick("close") }
            }
        }
    }
}

/**
 * A trade's levels for the rail: the entry, the stop with what it locks or
 * risks, and the channel's targets (or the broker's target) with their money.
 */
internal fun moveUnit(symbol: String): String {
    val s = symbol.uppercase()
    return if (listOf("GER40", "DE40", "DAX", "NAS100", "USTEC", "US100", "SP500", "SPX", "US500", "US30", "DJ30", "UK100", "JP225", "HK50", "USDX", "DXY", "BTC", "ETH", "SOL", "XRP").any { s.startsWith(it) }) "pts" else "pips"
}

internal fun formatMove(move: Double?, unit: String): String {
    val raw = TradeView.pipText(move)
    return if (unit == "pts") raw.replace(" pips", " pts") else raw
}

internal fun tradeLevels(trade: ManagedTrade, spec: CoreSpec?, plan: DeskPlan?, currency: String): List<Rail.Level> = buildList {
    // The same total the card's headline counts: price and the swap so far.
    fun cash(p: Double) = TradeView.cashAt(trade.buy, trade.entry, p, trade.volume, spec)?.plus(trade.swapAndCommission)
    fun fmtCash(v: Double) = if (currency.isNotBlank()) com.golddesk.mobile.data.Money.format(v, currency, signed = true) else signed(v)
    add(Rail.Level(trade.entry, Rail.Kind.ENTRY, "entry",
        if (trade.pending) "waits here" else if (trade.buy) "bought here" else "sold here", Rail.Tone.MUTED))
    if (trade.sl > 0) {
        val c = cash(trade.sl)
        val keeps = c != null && c > 0.004
        add(Rail.Level(trade.sl, Rail.Kind.STOP, "stop",
            c?.let { (if (keeps) "locks " else if (it < -0.004) "risks " else "") + fmtCash(it) } ?: "",
            if (keeps) Rail.Tone.UP else Rail.Tone.DOWN))
    }
    val targets = plan?.targets.orEmpty().filter { it > 0 }
    if (targets.isNotEmpty()) targets.forEachIndexed { i, t ->
        add(Rail.Level(t, Rail.Kind.TARGET, "TP${i + 1}", cash(t)?.let { fmtCash(it) }.orEmpty(), Rail.Tone.UP))
    } else if (trade.tp > 0) add(Rail.Level(trade.tp, Rail.Kind.TARGET, "target", cash(trade.tp)?.let { fmtCash(it) }.orEmpty(), Rail.Tone.UP))
}

/**
 * What the stop means for the trade: a stop past the entry locks profit
 * ("locks +193.5 pips, +14.61"), one short of it says what it would lose.
 */
private val LINE_BREAK = 10.toChar().toString()

internal fun stopWords(pips: Double?, cash: Double?): String {
    val p = pips ?: return "—"
    val money = cash?.let { LINE_BREAK + signed(it) }.orEmpty()
    return when {
        p > 0.05 -> "locks ${TradeView.pipText(p)}$money"
        p < -0.05 -> "risks ${TradeView.pipText(p).removePrefix("-").removePrefix("−")}$money"
        else -> "at entry: no loss"
    }
}


/** What the desk will do with this trade, in one or two plain lines. */
@Composable
private fun DeskLine(trade: ManagedTrade, plan: DeskPlan?, current: Double, pip: Double, digits: Int) {
    val scheme = MaterialTheme.colorScheme
    val names = LocalStrategyNames.current
    val lines = buildList {
        if (plan == null) {
            add(originWords(trade.comment, trade.pending, names))
        } else {
            add("From ${plan.channel}" + if (plan.rules != null) " · ${plan.rules.summary()}" else "")
            if (!trade.pending) {
                TradeView.nextTarget(trade.buy, current, plan.targets)?.let { t ->
                    val step = TradeView.planAt(plan.rules, t.n)
                    add("Next target TP${t.n} ${tradePrice(t.price, digits)} (${TradeView.pipText(TradeView.pips(trade.buy, current, t.price, pip))})" + (step?.let { ": $it" } ?: ""))
                } ?: if (plan.targets.isNotEmpty() && current > 0) add("Past every posted target; the rest runs on the stop.") else Unit
            }
            if (plan.riskFree) add("Stop is at breakeven. Fees, financing and slippage can still create a loss.")
        }
    }
    Surface(color = scheme.surfaceVariant, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            lines.forEachIndexed { i, l ->
                Text(l, style = if (i == 0) MaterialTheme.typography.labelLarge else MaterialTheme.typography.bodySmall, color = if (i == 0) scheme.onSurface else scheme.onSurfaceVariant)
            }
        }
    }
}



/**
 * A position's profit from the live price, worked out on every tick so the
 * amount moves with the price; the broker's figure only arrives with each
 * account snapshot. Include the last confirmed swap and commission so a live
 * quote does not silently change net P&L into gross profit. Null for stale prices.
 */
internal fun liveNet(trade: ManagedTrade, spec: CoreSpec?, quote: CoreTick?, now: Long): Double? {
    if (trade.pending || spec == null || quote == null || !TradeMath.fresh(now, quote.timeMs, 60_000)) return null
    val current = if (trade.buy) quote.bid else quote.ask
    if (current <= 0 || spec.tickSize <= 0 || spec.tickValue <= 0) return null
    return (current - trade.entry) * (if (trade.buy) 1 else -1) / spec.tickSize * spec.tickValue * trade.volume + trade.swapAndCommission
}

/**
 * A signal's layers as one trade: the whole basket on one rail (filled
 * entries solid, waiting ones hollow), the stop, the average entry of what
 * has filled and the target, then each layer, which opens to its own card.
 */
@Composable
internal fun GroupCard(
    trades: List<ManagedTrade>,
    spec: CoreSpec?,
    quote: CoreTick?,
    now: Long,
    currency: String,
    writable: Boolean,
    onAction: (ManagedTrade, String) -> Unit,
    symbolLabel: String,
    plan: DeskPlan?,
    groupId: String,
    groupLabel: String? = null,
    onFastAction: ((ManagedTrade, String) -> Unit)? = null,
    onOverallBe: ((List<ManagedTrade>) -> Unit)? = null,
    onBulkClose: ((List<ManagedTrade>) -> Unit)? = null,
    onBulkCancel: ((List<ManagedTrade>) -> Unit)? = null,
    onGroup: ((String) -> Unit)? = null,
    onSplit: (() -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    val digits = spec?.digits ?: 2
    val pip = spec?.pipSize ?: 0.0
    val buy = trades.first().buy
    // In the order they happened: what has filled first, then what waits, each by its broker ticket
    // (tickets rise with time). By price, an add placed after the entry read as "Layer 1".
    val layers = trades.sortedWith(compareBy({ it.pending }, { it.ticket }))
    val filled = layers.filter { !it.pending }
    val waiting = layers.filter { it.pending }
    val openLots = filled.sumOf { it.volume }
    val average = if (openLots > 0) filled.sumOf { it.entry * it.volume } / openLots else layers.first().entry
    val merged = onSplit != null
    val word = if (merged) "trade" else "layer"
    // One price only when every leg has it: never the first leg's shown for all.
    val legs = filled.ifEmpty { layers }
    val stopsDiffer = legs.any { it.sl != legs.first().sl }
    val noStop = filled.count { it.sl <= 0 }
    val stop = if (stopsDiffer) 0.0 else legs.first().sl
    val target = if (legs.any { it.tp != legs.first().tp }) 0.0 else legs.first().tp
    val current = quote?.let { if (buy) it.bid else it.ask }?.takeIf { it > 0 } ?: 0.0
    val net = filled.sumOf { liveNet(it, spec, quote, now) ?: it.net }
    val sourceName = plan?.channel?.takeIf { it.isNotBlank() }
        ?: groupLabel?.takeIf { it.isNotBlank() && !it.equals(trades.first().symbol, ignoreCase = true) }
    val nearestWaiting = waiting.minByOrNull { kotlin.math.abs(it.entry - current) }
    val awayPips = if (filled.isEmpty() && current > 0.0 && pip > 0.0 && nearestWaiting != null) {
        kotlin.math.abs(nearestWaiting.entry - current) / pip
    } else null
    Surface(
        Modifier.fillMaxWidth().testTag("trade-group-$groupId"),
        shape = RoundedCornerShape(Radius.card), color = scheme.surface, border = BorderStroke(1.dp, scheme.outline),
    ) {
        var showLayers by rememberSaveable(groupId) { mutableStateOf(false) }
        Column(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        DirectionTag(buy, layers.first().direction)
                        Text(marketName(symbolLabel), style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    if (sourceName != null) {
                        Text(
                            sourceName,
                            style = MaterialTheme.typography.labelSmall,
                            color = scheme.primary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        "${filled.size} of ${layers.size} ${word}s filled · ${TradeMath.format(openLots)} lots open",
                        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant,
                    )
                    Text(
                        "Average ${tradePrice(average, digits)}" + if (current > 0 && filled.isNotEmpty()) " → ${tradePrice(current, digits)}" else "",
                        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1,
                    )
                }
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    if (filled.isNotEmpty()) MoneyText(net, currency)
                    else Text("waiting to fill", style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
                    if (current > 0 && filled.isNotEmpty()) Text(
                        TradeView.pipText(TradeView.pips(buy, average, current, pip)) + " from the average",
                        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant,
                    ) else if (awayPips != null) Text(
                        "${kotlin.math.round(awayPips).toInt()} pips away",
                        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant,
                    )
                    if (filled.isNotEmpty()) {
                        if (quote == null || !TradeMath.fresh(now, quote.timeMs, 60_000))
                            Text(TradeCardWords.lastPrice(quote?.timeMs ?: 0, now), style = MaterialTheme.typography.bodySmall, color = WarnAmber)
                        TradeCardWords.split(net, filled.sumOf { it.swapAndCommission })?.let {
                            Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1)
                        }
                    }
                }
            }

            // The basket on the rail: each layer, the average of what filled, the stop and the targets.
            val stopCash = filled.mapNotNull { TradeView.cashAt(it.buy, it.entry, stop, it.volume, spec) }.takeIf { it.isNotEmpty() }?.sum()
            val targets = plan?.targets.orEmpty().filter { it > 0 }.ifEmpty { listOfNotNull(target.takeIf { it > 0 }) }
            val groupLevels = buildList {
                layers.forEachIndexed { n, l -> add(Rail.Level(l.entry, Rail.Kind.ENTRY, "$word ${n + 1}", if (l.pending) "waiting" else "filled", Rail.Tone.MUTED)) }
                if (stop > 0) add(Rail.Level(stop, Rail.Kind.STOP, "stop", stopCash?.let { (if (it > 0.004) "locks " else "risks ") + signed(it) }.orEmpty(),
                    if ((stopCash ?: -1.0) > 0.004) Rail.Tone.UP else Rail.Tone.DOWN))
                targets.forEachIndexed { i, t ->
                    val c = filled.mapNotNull { TradeView.cashAt(it.buy, it.entry, t, it.volume, spec) }.takeIf { it.isNotEmpty() }?.sum()
                    add(Rail.Level(t, Rail.Kind.TARGET, if (targets.size > 1) "TP${i + 1}" else "target", c?.let { signed(it) }.orEmpty(), Rail.Tone.UP))
                }
            }
            LevelBar(groupLevels, now = current, entry = average, buy = buy)
            val swaps = filled.sumOf { it.swapAndCommission }
            // Stops that differ still add up to one worst case, as long as every leg has one.
            val stopTotal = filled.takeIf { it.isNotEmpty() && noStop == 0 }
                ?.mapNotNull { TradeView.cashAt(it.buy, it.entry, it.sl, it.volume, spec) }?.takeIf { it.size == filled.size }?.sum()?.plus(swaps)
            val from = current.takeIf { it > 0 } ?: average
            val next = targets.filter { (it - from) * (if (buy) 1 else -1) > 0 }.minByOrNull { kotlin.math.abs(it - from) }
            val nextTotal = next?.let { t -> filled.mapNotNull { TradeView.cashAt(it.buy, it.entry, t, it.volume, spec) }.takeIf { it.isNotEmpty() }?.sum()?.plus(swaps) }
            val unit = moveUnit(trades.first().symbol)
            Endings(
                stop = when {
                    stopsDiffer && stopTotal != null -> TradeCardWords.ending("If every stop hits", stopTotal, currency, "stops differ", null, unit)
                    stop > 0 -> TradeCardWords.ending("If the stop hits", stopTotal, currency, tradePrice(stop, digits), TradeView.pips(true, from, stop, pip), unit)
                    else -> null
                },
                target = next?.let {
                    TradeCardWords.ending(if (targets.size > 1) "If all closes at TP${targets.indexOf(it) + 1}" else "If the target hits", nextTotal, currency,
                        tradePrice(it, digits), TradeView.pips(true, from, it, pip), unit)
                },
                noStop = if (stopsDiffer) "Stops differ" else "No stop",
                noTarget = if (targets.isNotEmpty()) "Past the targets" else "No target",
                explain = false,
                swapCounted = false,
            )
            if (noStop > 0) Text(if (noStop == filled.size) "No stop: nothing limits the loss." else "$noStop of ${filled.size} have no stop: nothing limits their loss.", style = MaterialTheme.typography.bodySmall, color = WarnAmber)

            if (filled.isNotEmpty() && (onOverallBe != null || onBulkClose != null)) {
                val beCheck = spec?.tradeLimits()?.let { limits ->
                    TradeMath.breakeven(buy, average, 0.0, quote?.bid ?: 0.0, quote?.ask ?: 0.0, limits)
                }
                val sign = if (buy) 1.0 else -1.0
                val needsMove = beCheck != null && beCheck.available && filled.any { it.sl <= 0.0 || (beCheck.price - it.sl) * sign > 1e-9 }
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (onOverallBe != null) {
                        ActionButton(
                            label = if (needsMove && beCheck != null) "Overall BE · ${tradePrice(beCheck.price, digits)}" else "Overall BE",
                            modifier = Modifier.weight(1f),
                            enabled = writable && needsMove,
                            tag = "group-be-$groupId",
                        ) { onOverallBe(filled) }
                    }
                    if (onBulkClose != null) {
                        ActionButton(
                            label = "Close all (${if (merged) layers.size else filled.size})",
                            modifier = Modifier.weight(1f),
                            enabled = writable,
                            danger = true,
                            tag = "group-close-$groupId",
                        ) { if (merged && onGroup != null) onGroup("close") else onBulkClose(filled) }
                    }
                }
            }
            if (waiting.isNotEmpty() && onBulkCancel != null) {
                ActionButton(
                    label = if (waiting.size > 1) "Cancel all ${waiting.size} pending" else "Cancel pending order",
                    modifier = Modifier.fillMaxWidth(),
                    enabled = writable,
                    danger = true,
                    tag = "group-cancel-$groupId",
                ) { onBulkCancel(waiting) }
            }

            if (onGroup != null) Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                ActionButton("Stop and target", Modifier.weight(1f), enabled = writable, tag = "group-levels-$groupId") { onGroup("levels") }
                if (filled.isNotEmpty()) ActionButton("Close half", Modifier.weight(1f), enabled = writable, tag = "group-half-$groupId") { onGroup("half") }
            }
            if (onSplit != null) ActionButton("Split into separate trades", Modifier.fillMaxWidth(), enabled = true, tag = "group-split-$groupId") { onSplit() }

            // The layers fold away: the bar already shows each one, filled or waiting.
            Surface(onClick = { showLayers = !showLayers }, color = scheme.surfaceVariant, shape = RoundedCornerShape(Radius.control),
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("layers-$groupId")) {
                Row(Modifier.padding(horizontal = Space.m), verticalAlignment = Alignment.CenterVertically) {
                    Text("${layers.size} ${word}s · manage each", style = MaterialTheme.typography.labelLarge, modifier = Modifier.weight(1f))
                    Text(if (showLayers) "Hide" else "Show", style = MaterialTheme.typography.labelLarge, color = scheme.primary)
                }
            }
            if (!showLayers) return@Column
            DeskLine(filled.firstOrNull() ?: layers.first(), plan, current, pip, digits)

            layers.forEachIndexed { n, trade ->
                var expanded by rememberSaveable(groupId, trade.ticket, trade.pending) { mutableStateOf(false) }
                val layerNet = if (trade.pending) null else liveNet(trade, spec, quote, now) ?: trade.net
                Surface(
                    onClick = { expanded = !expanded },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("layer-${trade.ticket}"),
                    shape = RoundedCornerShape(Radius.control),
                    color = if (trade.pending) scheme.surface else scheme.surfaceVariant,
                    border = if (trade.pending) BorderStroke(1.dp, scheme.outline) else null,
                ) {
                    Row(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                (if (merged) "" else if (n == 0 && !trade.pending) "Entry · " else "Add $n · ") + if (trade.pending) "waiting at ${tradePrice(trade.entry, digits)}" else "filled at ${tradePrice(trade.entry, digits)}",
                                style = MaterialTheme.typography.bodyMedium,
                                color = if (trade.pending) scheme.onSurfaceVariant else scheme.onSurface,
                            )
                            Text(
                                "${TradeMath.format(trade.volume)} lots · #${trade.ticket}" + if (expanded) " · tap to hide" else " · tap to manage",
                                style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant,
                            )
                        }
                        if (layerNet != null) MoneyText(layerNet, currency, big = false)
                    }
                }
                if (expanded) TradeCard(trade, spec, quote, now, currency, writable, onAction = { onAction(trade, it) }, symbolLabel = symbolLabel, plan = plan,
                    onFastAction = onFastAction?.let { fn -> { act -> fn(trade, act) } })
            }
        }
    }
}


/** Each strategy's own name by its id, for saying which one a trade belongs to. Empty until they are read. */
internal val LocalStrategyNames = androidx.compose.runtime.staticCompositionLocalOf<Map<String, String>> { emptyMap() }

/**
 * The name you gave the strategy behind a trade's broker comment ("st:<id>#…"),
 * or null when the comment is not a strategy's or the strategy is not known.
 * The broker keeps 31 characters, so a long id can arrive cut short: a cut id
 * of eight characters or more still finds its strategy.
 */
internal fun strategyName(comment: String, names: Map<String, String>): String? {
    val c = comment.trim()
    if (!c.startsWith("st:")) return null
    val id = c.removePrefix("st:").substringBefore('#').trim()
    if (id.isEmpty()) return null
    val name = names[id] ?: names.entries.singleOrNull { id.length >= 8 && it.key.startsWith(id) }?.value
    return name?.trim()?.takeIf { it.isNotEmpty() }
}

/** Where a trade came from, in words: a strategy by its name, else your own order or trade. Never the raw tag. */
internal fun originWords(comment: String, pending: Boolean, names: Map<String, String> = emptyMap()): String {
    val c = comment.trim()
    if (c.startsWith("st:")) {
        strategyName(c, names)?.let { return "From your strategy: $it" }
        val name = c.removePrefix("st:").substringBefore('#').split('_', '-').filter { it.isNotBlank() }
            .joinToString(" ") { w -> if (Regex("[mhdw][0-9]+", RegexOption.IGNORE_CASE).matches(w)) w.uppercase() else w }
            .replaceFirstChar { it.uppercase() }
        return if (name.isBlank()) "From a strategy" else "From $name strategy"
    }
    return if (pending) "Your order. It becomes a position when price reaches it." else "Your trade. Breakeven and trailing follow Trade management."
}
