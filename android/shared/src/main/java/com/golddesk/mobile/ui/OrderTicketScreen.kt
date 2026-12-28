package com.golddesk.mobile.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.OrderSize
import com.golddesk.mobile.data.TypedNumber
import com.golddesk.mobile.data.MarketCatalog
import com.golddesk.mobile.data.TicketRuleLine
import kotlinx.coroutines.launch
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.util.Locale
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.round

private const val MINUS = "\u2212"

/**
 * Broker-accurate position sizing, margin, spread cost, and optional two-target split math
 * for [OrderTicketScreen]. Uses `CoreSpec` so Gold, Forex, Indices, and Crypto size identically.
 */
object OrderTicketMath {

    /** The slider ends here, and nothing saved or preset goes past it. */
    const val MOST_RISK_PCT = 5.0
    const val LEAST_RISK_PCT = 0.05

    enum class SizingMode { RISK_PCT, RISK_PCT_BALANCE, RISK_CASH, FIXED_LOTS }

    data class TargetLeg(
        val label: String,
        val sharePct: Int,
        val lots: Double,
        val price: Double,
        val rewardCash: Double,
        val rrMultiple: Double,
    )

    data class Plan(
        val entryPrice: Double,
        val stopPrice: Double,
        val targetPrice: Double,
        val lots: Double,
        val stopPips: Double,
        val targetPips: Double,
        val riskCash: Double,
        val riskPct: Double,
        val rewardCash: Double,
        val rewardPct: Double,
        val rrRatio: Double?,
        val spreadPips: Double,
        val spreadCostCash: Double,
        val estimatedMargin: Double,
        val freeMarginAfter: Double,
        val legs: List<TargetLeg>,
        val validStop: Boolean,
        val validTarget: Boolean,
        val error: String?,
        /** What is wrong with the size alone, for under its box. */
        val sizeProblem: String? = null,
    )

    fun roundVolume(raw: Double, spec: CoreSpec): Double {
        if (!raw.isFinite() || raw <= 0.0) return spec.volumeMin
        val step = if (spec.volumeStep > 0.0) spec.volumeStep else 0.01
        val min = if (spec.volumeMin > 0.0) spec.volumeMin else step
        val max = if (spec.volumeMax >= min) spec.volumeMax else 100.0
        val stepped = floor((raw + 1e-9) / step) * step
        val clamped = stepped.coerceIn(min, max)
        return round(clamped * 10_000.0) / 10_000.0
    }

    fun calculate(
        isBuy: Boolean,
        orderKind: String, // "market", "limit", "stop"
        bid: Double,
        ask: Double,
        customEntry: Double?,
        stopPrice: Double?,
        targetPrice: Double?,
        sizingMode: SizingMode,
        riskPctInput: Double,
        riskCashInput: Double,
        fixedLotsInput: Double,
        equity: Double,
        freeMargin: Double,
        spec: CoreSpec,
        splitTarget: Boolean = false,
        balance: Double = equity,
        /** The trader's rule that asks for a stop on this market, if they have one. */
        stopRule: String? = null,
        splitEntry: Boolean = false,
        currency: String = "",
        /** Why the saved size is not used, when it is not. */
        lotsCleared: String? = null,
    ): Plan {
        val entry = when (orderKind) {
            "market" -> if (isBuy) ask else bid
            else -> customEntry ?: if (isBuy) ask else bid
        }
        // NaN is a box with something in it that is not a price. It must never be taken for "none".
        val sl = stopPrice?.takeIf { !it.isNaN() } ?: 0.0
        val tp = targetPrice?.takeIf { !it.isNaN() } ?: 0.0
        val pipSize = spec.pipSize.takeIf { it > 0 } ?: 0.01
        val tickSize = spec.tickSize.takeIf { it > 0 } ?: spec.point.takeIf { it > 0 } ?: 0.01
        // No spec means no money per tick: never guess one (a gold guess on EURUSD
        // sizes a $30 risk as $30,000). Risk sizing then waits for the broker's details.
        val tickValue = spec.tickValue.takeIf { it > 0 } ?: 0.0
        val moneyKnown = tickValue > 0.0

        val validStop = sl > 0.0 && entry > 0.0 && (if (isBuy) sl < entry else sl > entry)
        val validTarget = tp <= 0.0 || (entry > 0.0 && (if (isBuy) tp > entry else tp < entry))

        val slDist = if (validStop) abs(entry - sl) else 0.0
        val tpDist = if (tp > 0.0 && validTarget) abs(tp - entry) else 0.0
        val cashPerLotAtSl = if (slDist > 0.0) (slDist / tickSize) * tickValue else 0.0

        val rawLots = when (sizingMode) {
            SizingMode.FIXED_LOTS -> fixedLotsInput
            SizingMode.RISK_PCT -> {
                val targetRisk = equity * (riskPctInput / 100.0)
                if (cashPerLotAtSl > 0.0) targetRisk / cashPerLotAtSl else 0.0
            }
            SizingMode.RISK_PCT_BALANCE -> {
                val base = if (balance > 0.0) balance else equity
                val targetRisk = base * (riskPctInput / 100.0)
                if (cashPerLotAtSl > 0.0) targetRisk / cashPerLotAtSl else 0.0
            }
            SizingMode.RISK_CASH -> {
                if (cashPerLotAtSl > 0.0) riskCashInput.coerceAtLeast(0.0) / cashPerLotAtSl else 0.0
            }
        }
        // Refused as it was set, never moved into the market's range: a price typed as lots would become the largest order there is.
        val byPercent = sizingMode == SizingMode.RISK_PCT || sizingMode == SizingMode.RISK_PCT_BALANCE
        val sized = when {
            sizingMode == SizingMode.FIXED_LOTS -> OrderSize.ByRisk(rawLots, lotsCleared ?: OrderSize.problem(rawLots, spec))
            byPercent && riskPctInput > MOST_RISK_PCT -> OrderSize.ByRisk(0.0, "The most you can risk here is ${com.golddesk.mobile.trading.TradeMath.format(MOST_RISK_PCT)}%")
            byPercent && !(riskPctInput >= LEAST_RISK_PCT) -> OrderSize.ByRisk(0.0, "The least you can risk here is ${com.golddesk.mobile.trading.TradeMath.format(LEAST_RISK_PCT)}%")
            sizingMode == SizingMode.RISK_CASH && !(riskCashInput > 0.0) -> OrderSize.ByRisk(0.0, "Enter how much to risk")
            else -> OrderSize.byRisk(rawLots, spec, cashPerLotAtSl, currency)
        }
        val lots = if (sized.problem == null) OrderSize.exact(sized.lots) else 0.0

        val riskCash = cashPerLotAtSl * lots
        val rewardCash = if (tpDist > 0.0) (tpDist / tickSize) * tickValue * lots else 0.0
        val riskPct = if (equity > 0.0) (riskCash / equity) * 100.0 else 0.0
        val rewardPct = if (equity > 0.0) (rewardCash / equity) * 100.0 else 0.0
        val rr = if (slDist > 0.0 && tpDist > 0.0) tpDist / slDist else null

        val spreadDist = if (ask > 0.0 && bid > 0.0 && ask >= bid) ask - bid else 0.0
        val spreadPips = spreadDist / pipSize
        val spreadCostCash = (spreadDist / tickSize) * tickValue * lots

        val marginPerLot = if (spec.marginPerLot > 0.0) spec.marginPerLot else (entry * spec.contractSize * 0.01)
        val estMargin = marginPerLot * lots
        val freeAfter = freeMargin - estMargin

        // Two legs only when each half is at least the broker's minimum lot: the
        // legs always add up to the lots shown, never more.
        val leg1Lots = roundVolume(lots * 0.5, spec)
        val leg2Lots = roundVolume(lots - leg1Lots, spec)
        val canSplit = leg1Lots >= spec.volumeMin - 1e-9 && leg2Lots >= spec.volumeMin - 1e-9 &&
            abs(leg1Lots + leg2Lots - lots) < 1e-6
        val legs = if (splitTarget && validStop && slDist > 0.0 && canSplit) {
            val dir = if (isBuy) 1.0 else -1.0
            val tp1Price = entry + dir * slDist * 1.5
            val tp2Price = if (tp > 0.0 && validTarget) tp else entry + dir * slDist * 3.0
            val r2 = abs(tp2Price - entry) / slDist
            listOf(
                TargetLeg("TP1 · 50%", 50, leg1Lots, tp1Price, (abs(tp1Price - entry) / tickSize) * tickValue * leg1Lots, 1.5),
                TargetLeg("TP2 · 50% runner", 50, leg2Lots, tp2Price, (abs(tp2Price - entry) / tickSize) * tickValue * leg2Lots, r2),
            )
        } else {
            emptyList()
        }

        val err = when {
            entry <= 0.0 -> "Waiting for live price from broker"
            stopPrice?.isNaN() == true -> "The stop is not a price. Correct it, or clear the box for no stop"
            targetPrice?.isNaN() == true -> "The target is not a price. Correct it, or clear the box for no target"
            sl <= 0.0 && stopRule != null -> com.golddesk.mobile.data.StopRules.ask(stopRule)
            sl <= 0.0 && sizingMode != SizingMode.FIXED_LOTS -> "Add a stop to size by risk, or choose Lots"
            sl <= 0.0 && splitTarget -> "Add a stop to split into two targets, or turn the split off"
            sl <= 0.0 && splitEntry -> "Add a stop to split the entry, or turn the split off"
            sl != 0.0 && !validStop -> if (isBuy) "Stop must sit below entry" else "Stop must sit above entry"
            !validTarget -> if (isBuy) "Target must sit above entry" else "Target must sit below entry"
            !moneyKnown && sizingMode != SizingMode.FIXED_LOTS -> "Waiting for this market's details from the broker: use fixed lots"
            sized.problem != null -> sized.problem
            splitTarget && !OrderSize.limitsKnown(spec) -> "Waiting for this market's details from the broker: turn the split off"
            splitTarget && !canSplit -> "Too small to split: each half must be at least ${spec.volumeMin} lots"
            moneyKnown && estMargin > freeMargin && freeMargin > 0.0 -> "Not enough free margin for $lots lots"
            else -> null
        }

        return Plan(
            entryPrice = entry,
            stopPrice = sl,
            targetPrice = tp,
            lots = lots,
            stopPips = slDist / pipSize,
            targetPips = tpDist / pipSize,
            riskCash = riskCash,
            riskPct = riskPct,
            rewardCash = rewardCash,
            rewardPct = rewardPct,
            rrRatio = rr,
            spreadPips = spreadPips,
            spreadCostCash = spreadCostCash,
            estimatedMargin = estMargin,
            freeMarginAfter = freeAfter,
            legs = legs,
            validStop = validStop,
            validTarget = validTarget,
            error = err,
            sizeProblem = sized.problem,
        )
    }

    /** Compute a stop price `pips` away from entry on the protective side. */
    fun stopByPips(isBuy: Boolean, entry: Double, pips: Double, spec: CoreSpec): Double? {
        if (entry <= 0.0 || pips <= 0.0) return null
        val dist = pips * (spec.pipSize.takeIf { it > 0 } ?: 0.01)
        val px = if (isBuy) entry - dist else entry + dist
        return px.takeIf { it > 0.0 }
    }

    /** Compute a target price for a requested reward-to-risk multiple. */
    fun targetForRR(isBuy: Boolean, entry: Double, stop: Double, rr: Double): Double? {
        val dist = abs(entry - stop)
        if (entry <= 0.0 || stop <= 0.0 || dist <= 0.0) return null
        return if (isBuy) entry + dist * rr else entry - dist * rr
    }
}

/**
 * Calm, one-handed order ticket built directly on `CoreSession` and `docs/DESIGN.md`:
 *   - Simple on top: live Bid/Ask split, visual Stop-Entry-Target rail, quick Stop/Target chips, Risk % sizer
 *   - Full control one level down: expandable order type, split targets, margin & rulebook details
 *   - Safe two-step confirmation: "Review order" → "Place buy / sell" (never accidental 1-tap)
 *   - Respects armed state, hub lock, and broker-side stop & target through `session.client.mutate(...)`.
 */
@Composable
fun OrderTicketScreen(
    session: CoreSession,
    symbol: String,
    defaultRiskPct: Double = 1.0,
    /** How the trader sizes quick trades; the ticket starts the same way. */
    sizing: com.golddesk.mobile.data.QuickTradeDefaults = com.golddesk.mobile.data.QuickTradeDefaults(),
    contentPadding: PaddingValues = PaddingValues(0.dp),
    onDone: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    val state = session.state
    val tick = session.quotes[symbol] ?: state?.quotes?.get(symbol)
    val spec = state?.specs?.get(symbol) ?: OrderSize.undescribed(symbol)
    val digits = spec.digits.coerceIn(0, 6)
    // The account's own currency; blank until the broker has said, never a guess.
    val currency = state?.currency.orEmpty()
    val armed = state?.engine?.armed == true

    var isBuy by remember { mutableStateOf(true) }
    var orderKind by remember { mutableStateOf("market") } // market | limit | stop
    var sizingMode by remember { mutableStateOf(when (sizing.mode) {
        "percent" -> OrderTicketMath.SizingMode.RISK_PCT
        "cash" -> OrderTicketMath.SizingMode.RISK_CASH
        else -> OrderTicketMath.SizingMode.FIXED_LOTS
    }) }
    var riskPct by remember { mutableDoubleStateOf((if (sizing.mode == "percent") sizing.riskPct else defaultRiskPct)) }
    var riskCashText by remember { mutableStateOf(com.golddesk.mobile.trading.TradeMath.format(sizing.riskCash)) }
    var lotsText by remember { mutableStateOf(com.golddesk.mobile.trading.TradeMath.format(sizing.lots)) }
    // Where the size in the box came from: the trader just now, or saved (and a preset is kept too), which may be what the old typing fault left.
    var lotsSet by remember { mutableStateOf(sizing.lotsSet) }
    var lotsPreset by remember { mutableStateOf(false) }
    val lotsWere = OrderSize.typed(lotsText).takeIf { !lotsSet && (if (lotsPreset) OrderSize.isMost(it, spec) else OrderSize.mayBeSpoiled(it, state?.specs?.get(symbol))) } ?: 0.0
    var entryText by remember { mutableStateOf("") }
    var slText by remember { mutableStateOf("") }
    var tpText by remember { mutableStateOf("") }
    var splitTarget by remember { mutableStateOf(false) }
    var showDetails by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf(false) }
    // The plan the owner reviewed: Place sends exactly this, not a size re-worked on a later tick.
    var reviewed by remember { mutableStateOf<OrderTicketMath.Plan?>(null) }
    // Place comes alive a moment after Review, so a double tap on Review cannot place.
    var placeReady by remember { mutableStateOf(false) }
    LaunchedEffect(confirming) {
        placeReady = false
        if (confirming) { kotlinx.coroutines.delay(700); placeReady = true }
    }
    var submitting by remember { mutableStateOf(false) }
    var ruleLines by remember { mutableStateOf<List<TicketRuleLine>>(emptyList()) }

    val bid = tick?.bid ?: 0.0
    val ask = tick?.ask ?: 0.0

    var cancelIfTp1Hit by remember { mutableStateOf(false) }
    var expiryHours by remember { mutableStateOf(0) } // 0 = GTC, 4 = 4h, 24 = End of day
    var ocoStraddle by remember { mutableStateOf(false) }
    var ocoSecondEntryText by remember { mutableStateOf("") }
    var splitEntryZone by remember { mutableStateOf(false) }
    var zoneSecondEntryText by remember { mutableStateOf("") }
    val stopRule = rememberStopRule(session, symbol)

    val plan = remember(
        isBuy, orderKind, bid, ask, entryText, slText, tpText,
        sizingMode, riskPct, riskCashText, lotsText, state?.equity, state?.marginFree, spec, splitTarget, stopRule, splitEntryZone, lotsWere,
    ) {
        OrderTicketMath.calculate(
            isBuy = isBuy,
            orderKind = orderKind,
            bid = bid,
            ask = ask,
            customEntry = TypedNumber.read(entryText)?.takeIf { it > 0 },
            stopPrice = TypedNumber.read(slText) ?: Double.NaN,
            targetPrice = TypedNumber.read(tpText) ?: Double.NaN,
            sizingMode = sizingMode,
            riskPctInput = riskPct,
            riskCashInput = TypedNumber.read(riskCashText) ?: 0.0,
            fixedLotsInput = OrderSize.typed(lotsText),
            equity = state?.equity ?: 0.0,
            freeMargin = state?.marginFree ?: 0.0,
            spec = spec,
            splitTarget = splitTarget,
            balance = state?.balance?.takeIf { it > 0.0 } ?: (state?.equity ?: 0.0),
            stopRule = stopRule,
            splitEntry = orderKind != "market" && splitEntryZone,
            currency = currency,
            lotsCleared = if (lotsWere > 0) OrderSize.spoiledWords(lotsWere, spec) else null,
        )
    }

    val appContext = androidx.compose.ui.platform.LocalContext.current.applicationContext
    var presets by remember(session) { mutableStateOf<List<com.golddesk.mobile.data.ExecutionPresetDto>>(emptyList()) }
    var atmPresets by remember { mutableStateOf(AtmPresets.DEFAULTS) }
    var selectedAtmId by remember { mutableStateOf<String?>(null) }
    var serverPreview by remember { mutableStateOf<com.golddesk.mobile.data.TicketPreviewResponse?>(null) }

    LaunchedEffect(session) {
        if (session.connected) {
            runCatching { session.client.tradePresets() }.onSuccess { presets = it }
        }
        runCatching {
            val hubClient = com.golddesk.mobile.hub.HubRuntime.session(appContext)
                ?.takeIf { it.auth.signedIn }
                ?.client
            val raw = hubClient?.chartWorkspaceJson()
            if (!raw.isNullOrBlank()) {
                val root = com.golddesk.mobile.hub.HubJson.parseToJsonElement(raw).jsonObject
                val payload = root["workspace"]?.jsonObject?.get("workspace")?.jsonObject
                val arr = payload?.get("atmTemplates")?.jsonArray
                atmPresets = AtmPresets.parseList(arr)
                val activeId = payload?.get("activeAtmId")?.jsonPrimitive?.content
                if (!activeId.isNullOrBlank() && atmPresets.any { it.id == activeId }) {
                    selectedAtmId = activeId
                }
            }
        }
    }

    LaunchedEffect(symbol, isBuy, plan.lots, plan.stopPrice, plan.targetPrice, orderKind) {
        if (plan.lots > 0.0 && session.connected) {
            runCatching {
                session.client.ruleStatus(symbol, isBuy, plan.lots, plan.stopPrice, plan.targetPrice)
            }.onSuccess { ruleLines = it }
            val modeDto = when (sizingMode) {
                OrderTicketMath.SizingMode.RISK_PCT -> com.golddesk.mobile.data.SizeModeDto("risk_pct_equity", riskPct)
                OrderTicketMath.SizingMode.RISK_PCT_BALANCE -> com.golddesk.mobile.data.SizeModeDto("risk_pct_balance", riskPct)
                OrderTicketMath.SizingMode.RISK_CASH -> com.golddesk.mobile.data.SizeModeDto("fixed_cash", TypedNumber.read(riskCashText) ?: 0.0)
                OrderTicketMath.SizingMode.FIXED_LOTS -> com.golddesk.mobile.data.SizeModeDto("fixed_lots", plan.lots)
            }
            val tps = if (plan.targetPrice > 0.0) listOf(plan.targetPrice to 100.0) else emptyList()
            runCatching {
                session.client.tradePreview(
                    symbol = symbol,
                    isBuy = isBuy,
                    entryPrice = if (orderKind == "market") null else plan.entryPrice,
                    sl = plan.stopPrice,
                    tpLegs = tps,
                    sizeMode = modeDto,
                )
            }.onSuccess { serverPreview = it }
        }
    }

    fun fmtP(p: Double): String = String.format(Locale.UK, "%.${digits}f", p)
    fun resetConfirm() { confirming = false }

    Column(modifier = Modifier.fillMaxSize().padding(contentPadding)) {
        // Scrollable form body
        Column(
            modifier = Modifier
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // Header
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(
                        MarketCatalog.descriptionOf(symbol),
                        style = MaterialTheme.typography.headlineSmall,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        "$symbol · Spread ${String.format(Locale.UK, "%.1f", plan.spreadPips)} pips (${formatTicketMoney(plan.spreadCostCash, currency)})",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                TextButton(onClick = onDone, enabled = !submitting) { Text("Close") }
            }

            // Disarmed caution banner (DESIGN.md: filled caution strip with triangle + words)
            if (!armed) {
                val (fg, bg) = Tone.CAUTION.colors()
                Surface(
                    color = bg,
                    shape = RoundedCornerShape(Radius.panel),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        "▲ Disarmed — arm the engine on Today before placing orders.",
                        color = fg,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                    )
                }
            }

            // Live Sell / Buy quote selector
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                QuoteDirectionTile(
                    label = "▼ Sell",
                    price = bid,
                    digits = digits,
                    selected = !isBuy,
                    tint = LossRed,
                    modifier = Modifier.weight(1f),
                    onClick = { isBuy = false; resetConfirm() },
                )
                QuoteDirectionTile(
                    label = "▲ Buy",
                    price = ask,
                    digits = digits,
                    selected = isBuy,
                    tint = ProfitGreen,
                    modifier = Modifier.weight(1f),
                    onClick = { isBuy = true; resetConfirm() },
                )
            }

            // Visual Stop — Entry — Target rail (proportional scale)
            OrderPriceRail(plan = plan, currency = currency, digits = digits)

            // 1-tap Cross-Platform ATM Strategy Presets (synced via /v1/me/chart-workspace)
            if (atmPresets.isNotEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        "ATM Strategy",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        atmPresets.forEach { atm ->
                            FilterChip(
                                selected = selectedAtmId == atm.id,
                                onClick = {
                                    selectedAtmId = atm.id
                                    when (atm.sizingMode) {
                                        "risk_pct" -> {
                                            sizingMode = OrderTicketMath.SizingMode.RISK_PCT
                                            riskPct = atm.sizingValue
                                        }
                                        "risk_cash" -> {
                                            sizingMode = OrderTicketMath.SizingMode.RISK_CASH
                                            riskCashText = String.format(Locale.UK, "%.2f", atm.sizingValue)
                                        }
                                        "fixed_lots" -> {
                                            sizingMode = OrderTicketMath.SizingMode.FIXED_LOTS
                                            lotsText = com.golddesk.mobile.trading.TradeMath.format(atm.sizingValue); lotsSet = false; lotsPreset = true
                                        }
                                    }
                                    splitTarget = atm.usesSplitTarget
                                    cancelIfTp1Hit = atm.cancelIfTp1Hit
                                    expiryHours = if (atm.pendingExpiryMin >= 60) (atm.pendingExpiryMin / 60).coerceAtMost(24) else 0
                                    val slPx = TypedNumber.read(slText)
                                    if (slPx != null && slPx > 0.0 && plan.entryPrice > 0.0) {
                                        OrderTicketMath.targetForRR(isBuy, plan.entryPrice, slPx, atm.primaryRr)
                                            ?.let { tpText = fmtP(it) }
                                    }
                                    resetConfirm()
                                },
                                label = { Text(atm.name, style = MaterialTheme.typography.labelSmall) },
                            )
                        }
                    }
                }
            }

            // 1-tap Saved Execution Presets strip (backed by gd-sizing)
            if (presets.isNotEmpty()) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    presets.forEach { preset ->
                        FilterChip(
                            selected = false,
                            onClick = {
                                when (preset.sizeMode.mode) {
                                    "risk_pct_equity", "risk_pct_balance" -> {
                                        sizingMode = OrderTicketMath.SizingMode.RISK_PCT
                                        riskPct = preset.sizeMode.value
                                    }
                                    "fixed_cash" -> {
                                        sizingMode = OrderTicketMath.SizingMode.RISK_CASH
                                        riskCashText = String.format(Locale.UK, "%.2f", preset.sizeMode.value)
                                    }
                                    "fixed_lots" -> {
                                        sizingMode = OrderTicketMath.SizingMode.FIXED_LOTS
                                        lotsText = com.golddesk.mobile.trading.TradeMath.format(preset.sizeMode.value); lotsSet = false; lotsPreset = true
                                    }
                                }
                                cancelIfTp1Hit = preset.cancelPendingIfTp1Hit
                                val slPx = TypedNumber.read(slText)
                                if (slPx != null && slPx > 0.0 && plan.entryPrice > 0.0) {
                                    OrderTicketMath.targetForRR(isBuy, plan.entryPrice, slPx, preset.defaultRr)?.let { tpText = fmtP(it) }
                                }
                                resetConfirm()
                            },
                            label = { Text(preset.name, style = MaterialTheme.typography.labelSmall) },
                        )
                    }
                }
            }

            // Live Account Guardian & Spread-Guard verdict from Rust gd-sizing / gd-propguard
            serverPreview?.let { sp ->
                if (!sp.propGuard.allowed) {
                    Surface(
                        color = LossRed.copy(alpha = 0.14f),
                        shape = RoundedCornerShape(Radius.panel),
                        border = BorderStroke(1.dp, LossRed.copy(alpha = 0.55f)),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text("Account Guardian blocked", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = LossRed)
                            Text(sp.propGuard.reasons.joinToString(" "), style = MaterialTheme.typography.bodySmall, color = LossRed)
                            sp.propGuard.maxSafeRiskCash?.takeIf { it > 0.0 }?.let { safe ->
                                Text("Max safe risk: ${formatTicketMoney(safe, sp.currency)}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                } else if (sp.preview.warnings.isNotEmpty()) {
                    Surface(
                        color = WarnAmber.copy(alpha = 0.12f),
                        shape = RoundedCornerShape(Radius.panel),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(sp.preview.warnings.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = WarnAmber, modifier = Modifier.padding(10.dp))
                    }
                }
            }

            // Order type segmented bar
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                listOf("market" to "Market", "limit" to "Limit order", "stop" to "Stop order").forEachIndexed { idx, (k, label) ->
                    SegmentedButton(
                        selected = orderKind == k,
                        onClick = {
                            orderKind = k
                            resetConfirm()
                            if (k != "market" && entryText.isBlank() && plan.entryPrice > 0) entryText = fmtP(plan.entryPrice)
                        },
                        shape = SegmentedButtonDefaults.itemShape(idx, 3),
                    ) { Text(label) }
                }
            }

            if (orderKind != "market") {
                OutlinedTextField(
                    value = entryText,
                    onValueChange = { entryText = it; resetConfirm() },
                    label = { Text(if (orderKind == "limit") "Limit entry price" else "Stop entry price") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            // Stop & Target panel with 1-handed quick distance chips
            InkPanel {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        OutlinedTextField(
                            value = slText,
                            onValueChange = { slText = it; resetConfirm() },
                            label = { Text("Stop") },
                            supportingText = {
                                if (plan.validStop) Text("$MINUS${String.format(Locale.UK, "%.1f", plan.stopPips)} pips")
                                else if (slText.isNotBlank()) Text("Wrong side", color = LossRed)
                                else if (stopRule != null) Text("Your rule asks for one", color = WarnAmber)
                                else Text("Optional")
                            },
                            isError = slText.isNotBlank() && !plan.validStop,
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = tpText,
                            onValueChange = { tpText = it; resetConfirm() },
                            label = { Text("Target") },
                            supportingText = {
                                if (plan.targetPips > 0) Text("+${String.format(Locale.UK, "%.1f", plan.targetPips)} pips")
                                else if (!plan.validTarget) Text("Wrong side", color = LossRed)
                                else Text("Optional")
                            },
                            isError = !plan.validTarget,
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            modifier = Modifier.weight(1f),
                        )
                    }

                    // Quick stop pips row (one-handed setup)
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Stop:", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        listOf(15.0, 30.0, 50.0, 100.0).forEach { pips ->
                            FilterChip(
                                selected = plan.validStop && abs(plan.stopPips - pips) < 0.8,
                                onClick = {
                                    OrderTicketMath.stopByPips(isBuy, plan.entryPrice, pips, spec)?.let {
                                        slText = fmtP(it)
                                        resetConfirm()
                                    }
                                },
                                label = { Text("${pips.toInt()}p") },
                            )
                        }
                    }

                    // Quick reward-to-risk target chips once Stop is set
                    if (plan.validStop) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text("Target:", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            listOf(1.5, 2.0, 3.0, 5.0).forEach { mult ->
                                FilterChip(
                                    selected = plan.rrRatio != null && abs(plan.rrRatio - mult) < 0.08,
                                    onClick = {
                                        OrderTicketMath.targetForRR(isBuy, plan.entryPrice, plan.stopPrice, mult)?.let {
                                            tpText = fmtP(it)
                                            resetConfirm()
                                        }
                                    },
                                    label = { Text("1:${if (mult % 1.0 == 0.0) mult.toInt() else mult}") },
                                )
                            }
                        }
                    }
                }
            }

            // Position size panel
            InkPanel {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Position size", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text(
                            if (plan.lots > 0.0) OrderSize.words(plan.lots) else "No size yet",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        listOf(
                            OrderTicketMath.SizingMode.RISK_PCT to "% Eq",
                            OrderTicketMath.SizingMode.RISK_PCT_BALANCE to "% Bal",
                            OrderTicketMath.SizingMode.RISK_CASH to currency.ifBlank { "Cash" },
                            OrderTicketMath.SizingMode.FIXED_LOTS to "Lots",
                        ).forEachIndexed { i, (m, label) ->
                            SegmentedButton(
                                selected = sizingMode == m,
                                onClick = { sizingMode = m; resetConfirm() },
                                shape = SegmentedButtonDefaults.itemShape(i, 4),
                            ) { Text(label, maxLines = 1) }
                        }
                    }
                    when (sizingMode) {
                        OrderTicketMath.SizingMode.RISK_PCT, OrderTicketMath.SizingMode.RISK_PCT_BALANCE -> {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                listOf(0.25, 0.5, 1.0, 2.0).forEach { pct ->
                                    FilterChip(
                                        selected = abs(riskPct - pct) < 0.05,
                                        onClick = { riskPct = pct; resetConfirm() },
                                        label = { Text("$pct%") },
                                    )
                                }
                            }
                            Slider(
                                value = riskPct.toFloat().coerceIn(0.1f, 5.0f),
                                onValueChange = { riskPct = round(it * 20.0) / 20.0; resetConfirm() },
                                valueRange = 0.1f..5.0f,
                            )
                        }
                        OrderTicketMath.SizingMode.RISK_CASH -> {
                            OutlinedTextField(
                                value = riskCashText,
                                onValueChange = { riskCashText = it; resetConfirm() },
                                label = { Text(if (currency.isBlank()) "Maximum loss" else "Maximum loss ($currency)") },
                                isError = plan.sizeProblem != null,
                                supportingText = plan.sizeProblem?.let { { Text("$it.") } },
                                singleLine = true,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        OrderTicketMath.SizingMode.FIXED_LOTS -> {
                            OutlinedTextField(
                                value = if (lotsWere > 0) "" else lotsText,
                                onValueChange = { lotsText = it; lotsSet = true; resetConfirm() },
                                label = { Text("Volume (lots)") },
                                isError = plan.sizeProblem != null,
                                supportingText = plan.sizeProblem?.let { { Text("$it.") } },
                                singleLine = true,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                }
            }

            // Progressive disclosure: one level down for split target, margin & rulebook check
            InkPanel {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { showDetails = !showDetails }
                            .padding(vertical = 2.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("Order details & split targets", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Text(
                                "Margin ${formatTicketMoney(plan.estimatedMargin, currency)} · Free after ${formatTicketMoney(plan.freeMarginAfter, currency)}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Text(
                            if (showDetails) "Hide" else "Show ›",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }

                    AnimatedVisibility(visible = showDetails) {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            HorizontalDivider()
                            // Stays while it is on, so it can always be turned off again.
                            if (plan.validStop || splitTarget) {
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text("Split into two targets", style = MaterialTheme.typography.bodyMedium)
                                        Text(
                                            "50% at 1.5R (breakeven), 50% runner to final target",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                    Switch(checked = splitTarget, onCheckedChange = { splitTarget = it; resetConfirm() })
                                }
                                plan.legs.forEach { leg ->
                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                        Text("${leg.label} (${String.format(Locale.UK, "%.2f", leg.lots)})", style = MaterialTheme.typography.bodySmall)
                                        Text(
                                            "${fmtP(leg.price)} · ▲ +${formatTicketMoney(leg.rewardCash, currency)}",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = ProfitGreen,
                                        )
                                    }
                                }
                                HorizontalDivider()
                            }
                            if (orderKind != "market") {
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text("Cancel if TP hit before entry", style = MaterialTheme.typography.bodyMedium)
                                        Text(
                                            "Auto-cancels unfilled limit/stop if price reaches target first",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                    Switch(checked = cancelIfTp1Hit, onCheckedChange = { cancelIfTp1Hit = it; resetConfirm() })
                                }
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Text("Expiry:", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    for ((hrs, lbl) in listOf(0 to "GTC", 4 to "4h", 24 to "24h")) {
                                        FilterChip(selected = expiryHours == hrs, onClick = { expiryHours = hrs; resetConfirm() }, label = { Text(lbl) })
                                    }
                                }
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text("OCO straddle pair", style = MaterialTheme.typography.bodyMedium)
                                        Text("Places an opposite-side sibling order; whichever fills cancels the other", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    Switch(checked = ocoStraddle, onCheckedChange = { ocoStraddle = it; if (it) splitEntryZone = false; resetConfirm() })
                                }
                                if (ocoStraddle) {
                                    OutlinedTextField(
                                        value = ocoSecondEntryText,
                                        onValueChange = { ocoSecondEntryText = it; resetConfirm() },
                                        label = { Text(if (isBuy) "Opposite Sell trigger price" else "Opposite Buy trigger price") },
                                        singleLine = true,
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                        modifier = Modifier.fillMaxWidth(),
                                    )
                                }
                                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text("Split-entry zone ladder", style = MaterialTheme.typography.bodyMedium)
                                        Text("Splits one total risk budget cleanly across two entry prices in a zone", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    Switch(checked = splitEntryZone, onCheckedChange = { splitEntryZone = it; if (it) ocoStraddle = false; resetConfirm() })
                                }
                                if (splitEntryZone) {
                                    OutlinedTextField(
                                        value = zoneSecondEntryText,
                                        onValueChange = { zoneSecondEntryText = it; resetConfirm() },
                                        label = { Text("Second zone entry price") },
                                        singleLine = true,
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                        modifier = Modifier.fillMaxWidth(),
                                    )
                                }
                                HorizontalDivider()
                            }
                            DetailLine("Required margin", formatTicketMoney(plan.estimatedMargin, currency), MaterialTheme.colorScheme.onSurface)
                            DetailLine("Free margin after", formatTicketMoney(plan.freeMarginAfter, currency), if (plan.freeMarginAfter > 0) MaterialTheme.colorScheme.onSurface else LossRed)
                            DetailLine("Estimated spread cost", formatTicketMoney(plan.spreadCostCash, currency), MaterialTheme.colorScheme.onSurfaceVariant)
                            if (ruleLines.isNotEmpty()) {
                                HorizontalDivider()
                                Text("Your rules on this order", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
                                ruleLines.forEach { l ->
                                    Text("• ${l.text}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        }
                    }
                }
            }

            plan.error?.let { err ->
                Text("▲ $err", style = MaterialTheme.typography.bodySmall, color = LossRed)
            }
            if (plan.error == null && !OrderSize.limitsKnown(spec)) Text(OrderSize.NOT_KNOWN, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        // Sticky bottom action bar with safe 2-step confirmation (never accidental 1-tap)
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(
                        if (plan.validStop) "Risk ▼ $MINUS${formatTicketMoney(plan.riskCash, currency)} (${String.format(Locale.UK, "%.1f%%", plan.riskPct)})"
                        else "No stop",
                        style = MaterialTheme.typography.labelMedium,
                        color = if (plan.validStop) LossRed else MaterialTheme.colorScheme.onSurface,
                    )
                    Text(
                        if (plan.rewardCash > 0) "Target ▲ +${formatTicketMoney(plan.rewardCash, currency)}" else if (plan.lots > 0.0) OrderSize.words(plan.lots) else "",
                        style = MaterialTheme.typography.labelMedium,
                        color = if (plan.rewardCash > 0) ProfitGreen else MaterialTheme.colorScheme.onSurface,
                    )
                }

                StopWarningLine(session, symbol, if (plan.stopPrice > 0 && plan.entryPrice > 0) abs(plan.entryPrice - plan.stopPrice) else null)

                val canAct = armed && session.connected && plan.error == null && !submitting && plan.lots > 0.0
                val actionLabel = "${if (isBuy) "Buy" else "Sell"} ${if (plan.lots > 0.0) com.golddesk.mobile.trading.TradeMath.format(plan.lots) + " " else ""}$symbol at ${fmtP(plan.entryPrice)}"

                if (!confirming) {
                    Button(
                        onClick = { reviewed = plan; confirming = true },
                        enabled = canAct,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
                        shape = RoundedCornerShape(Radius.control),
                    ) {
                        Text("Review order · $actionLabel", fontWeight = FontWeight.SemiBold)
                    }
                } else {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(
                            onClick = { confirming = false },
                            enabled = !submitting,
                            modifier = Modifier.weight(0.42f).heightIn(min = 52.dp),
                            shape = RoundedCornerShape(Radius.control),
                        ) {
                            Text("Keep editing")
                        }
                        val tint = if (isBuy) ProfitGreen else LossRed
                        Button(
                            onClick = {
                                val p = reviewed
                                if (submitting || !placeReady || p == null) return@Button
                                // Said before anything goes: two orders without their link are not what was asked for.
                                if (session.paper != null && (ocoStraddle || orderKind != "market" && (cancelIfTp1Hit || expiryHours > 0))) { onError(IllegalStateException(PaperWords.NO_LINKS)); return@Button }
                                submitting = true
                                scope.launch {
                                    val side = if (isBuy) "buy" else "sell"
                                    try {
                                        if (!SizeAsk.ok(session, symbol, p.lots)) return@launch
                                        val comment = if (splitTarget) "mobile_split" else if (ocoStraddle) "mobile_oco" else if (splitEntryZone) "mobile_zone" else "mobile"
                                        val orders = when {
                                            orderKind != "market" && splitEntryZone -> {
                                                val e2 = TypedNumber.read(zoneSecondEntryText)
                                                val entries = if (e2 != null && e2 > 0.0) listOf(p.entryPrice, e2) else listOf(p.entryPrice)
                                                val zoneLegs = runCatching {
                                                    session.client.tradeSplitZone(symbol, isBuy, entries, p.stopPrice, p.riskCash)
                                                }.getOrNull().orEmpty()
                                                if (zoneLegs.isNotEmpty()) {
                                                    zoneLegs.map { leg ->
                                                        buildTicketCommand(symbol, isBuy, orderKind, leg.volume, leg.entry, p.stopPrice, p.targetPrice, comment) to leg.riskCash
                                                    }
                                                } else {
                                                    listOf(buildTicketCommand(symbol, isBuy, orderKind, p.lots, p.entryPrice, p.stopPrice, p.targetPrice, comment) to p.riskCash)
                                                }
                                            }
                                            orderKind != "market" && ocoStraddle -> {
                                                val e2 = TypedNumber.read(ocoSecondEntryText)
                                                val slDist = abs(p.entryPrice - p.stopPrice)
                                                val tpDist = if (p.targetPrice > 0.0) abs(p.targetPrice - p.entryPrice) else 0.0
                                                val leg1 = buildTicketCommand(symbol, isBuy, orderKind, p.lots, p.entryPrice, p.stopPrice, p.targetPrice, comment) to p.riskCash
                                                if (e2 != null && e2 > 0.0) {
                                                    val oppBuy = !isBuy
                                                    // The other side gets a stop or target only when this one has it.
                                                    val oppSl = if (p.stopPrice <= 0.0) 0.0 else if (oppBuy) e2 - slDist else e2 + slDist
                                                    val oppTp = if (tpDist <= 0.0) 0.0 else if (oppBuy) e2 + tpDist else e2 - tpDist
                                                    listOf(leg1, buildTicketCommand(symbol, oppBuy, orderKind, p.lots, e2, oppSl, oppTp, comment) to p.riskCash)
                                                } else {
                                                    listOf(leg1)
                                                }
                                            }
                                            splitTarget && p.legs.size == 2 -> {
                                                p.legs.map { leg ->
                                                    val share = if (p.lots > 0.0) p.riskCash * leg.lots / p.lots else 0.0
                                                    buildTicketCommand(symbol, isBuy, orderKind, leg.lots, p.entryPrice, p.stopPrice, leg.price, comment) to share
                                                }
                                            }
                                            else -> {
                                                listOf(buildTicketCommand(symbol, isBuy, orderKind, p.lots, p.entryPrice, p.stopPrice, p.targetPrice, comment) to p.riskCash)
                                            }
                                        }
                                        val said = "${side.replaceFirstChar { it.uppercase() }} ${String.format(Locale.UK, "%.2f", p.lots)} $symbol"
                                        // More than one part: the engine writes them all down first, so one that is missing is
                                        // said on opening the app, whatever stopped it.
                                        val tied = orderKind != "market" && (cancelIfTp1Hit || expiryHours > 0)
                                        if (session.paper == null && (orders.size > 1 || tied)) {
                                            val sent = runCatching {
                                                session.client.placePlan(com.golddesk.mobile.data.OrderPlans.request(
                                                    orders, link = ocoStraddle && orders.size == 2,
                                                    offAt = if (tied && expiryHours > 0) System.currentTimeMillis() + expiryHours * 3_600_000L else null,
                                                    offPrice = p.targetPrice.takeIf { tied && cancelIfTp1Hit && it > 0.0 },
                                                ))
                                            }
                                            sent.exceptionOrNull()?.let { if (it is kotlinx.coroutines.CancellationException) throw it }
                                            // An engine from before this has sent nothing, and takes them one by one below.
                                            if ((sent.exceptionOrNull() as? com.golddesk.mobile.data.CoreError)?.code != 404) {
                                                val answer = sent.getOrNull()
                                                val failed = sent.exceptionOrNull()?.let { com.golddesk.mobile.data.SendState.of(it) }
                                                when {
                                                    answer?.ok == true -> { onInfo("$said: confirmed by the broker"); onDone() }
                                                    answer != null && answer.placed == 0 && !answer.unknown -> { confirming = false; onError(IllegalStateException("$said: refused. ${answer.stopped.orEmpty()}")) }
                                                    answer != null -> { onError(IllegalStateException("$said: ${com.golddesk.mobile.data.OrderPlans.left(answer, orders.size)}.")); onDone() }
                                                    failed is com.golddesk.mobile.data.SendState.Refused -> { confirming = false; onError(IllegalStateException("$said: ${failed.words()}")) }
                                                    else -> { onError(IllegalStateException("$said: ${failed?.words().orEmpty()} Check your trades before trying again.")); onDone() }
                                                }
                                                session.refresh()
                                                return@launch
                                            }
                                        }
                                        // Only the broker's answer says placed. A refusal stops here; a leg
                                        // already in is reported so it is never sent twice.
                                        var placed = 0
                                        var stopped: com.golddesk.mobile.data.SendState? = null
                                        val placedOrderTickets = mutableListOf<Long>()
                                        // What was asked for with the order and did not take: said, never dropped quietly.
                                        val left = mutableListOf<String>()
                                        for ((cmd, risk) in orders) {
                                            val rawResult = runCatching { session.client.placeByHand(cmd, riskCash = risk.takeIf { it > 0.0 }) }
                                            val answer = rawResult.fold({ com.golddesk.mobile.data.SendState.of(it) }, { com.golddesk.mobile.data.SendState.of(it) })
                                            if (answer is com.golddesk.mobile.data.SendState.Confirmed) {
                                                placed++
                                                val ordTicket = rawResult.getOrNull()?.order ?: 0L
                                                if (ordTicket > 0L) placedOrderTickets += ordTicket
                                                if (orderKind != "market" && ordTicket > 0L && (cancelIfTp1Hit || expiryHours > 0)) {
                                                    val expMs = if (expiryHours > 0) System.currentTimeMillis() + expiryHours * 3_600_000L else null
                                                    runCatching {
                                                        session.client.createPendingGuard(
                                                            ticket = ordTicket,
                                                            symbol = symbol,
                                                            isBuy = isBuy,
                                                            entryPrice = p.entryPrice,
                                                            invalidateAt = if (cancelIfTp1Hit && p.targetPrice > 0.0) p.targetPrice else null,
                                                            expireAtMs = expMs,
                                                        )
                                                    }.onFailure { left += "it will not cancel by itself" }
                                                }
                                            } else { stopped = answer; break }
                                        }
                                        if (ocoStraddle && placedOrderTickets.size == 2) {
                                            runCatching { session.client.createOco(symbol, placedOrderTickets[0], placedOrderTickets[1]) }.onFailure { left += "filling one will not cancel the other" }
                                        }
                                        val what = "${side.replaceFirstChar { it.uppercase() }} ${String.format(Locale.UK, "%.2f", p.lots)} $symbol"
                                        when {
                                            stopped == null && left.isNotEmpty() -> { onError(IllegalStateException("$what: placed, but ${left.distinct().joinToString(" and ")}. Do it yourself under Trades.")); onDone() }
                                            stopped == null -> { onInfo("$what: ${if (session.paper != null) "done on your paper account" else "confirmed by the broker"}"); onDone() }
                                            placed > 0 -> { onError(IllegalStateException("$what: leg 1 is in, leg 2 ${stopped.words(session.paper != null).replaceFirstChar { it.lowercase() }}")); onDone() }
                                            stopped is com.golddesk.mobile.data.SendState.Refused -> { confirming = false; onError(IllegalStateException("$what: ${stopped.words(session.paper != null)}")) }
                                            else -> { onError(IllegalStateException("$what: ${stopped.words(session.paper != null)} Check your trades before trying again.")); onDone() }
                                        }
                                    } finally {
                                        submitting = false
                                    }
                                }
                            },
                            enabled = canAct && placeReady,
                            modifier = Modifier.weight(0.58f).heightIn(min = 52.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = tint, contentColor = readableOn(tint)),
                            shape = RoundedCornerShape(Radius.control),
                        ) {
                            Text(
                                if (submitting) "Placing…" else "Place ${if (isBuy) "buy" else "sell"}",
                                fontWeight = FontWeight.Bold,
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * Proportional visual rail: Stop (square) ── Entry (bar) ── Target (triangle),
 * letting the trader read risk-to-reward geometry at a glance before placing.
 */
@Composable
private fun OrderPriceRail(plan: OrderTicketMath.Plan, currency: String, digits: Int) {
    val lossColor = LossRed
    val winColor = ProfitGreen
    val neutral = MaterialTheme.colorScheme.outline
    val entryColor = MaterialTheme.colorScheme.onSurface

    InkPanel {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    if (plan.validStop) "■ Stop ${String.format(Locale.UK, "%.${digits}f", plan.stopPrice)}" else "■ Stop not set",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (plan.validStop) lossColor else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                plan.rrRatio?.let { rr ->
                    Text(
                        "Reward : Risk  1 : ${String.format(Locale.UK, "%.2f", rr)}",
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                }
                Text(
                    if (plan.targetPrice > 0 && plan.validTarget) "▲ Target ${String.format(Locale.UK, "%.${digits}f", plan.targetPrice)}" else "▲ Open target",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (plan.targetPrice > 0 && plan.validTarget) winColor else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Canvas(modifier = Modifier.fillMaxWidth().height(22.dp)) {
                val h = size.height
                val w = size.width
                val pad = 10f
                val trackW = (w - pad * 2).coerceAtLeast(10f)
                val cy = h / 2f

                // Track background
                drawRoundRect(
                    color = neutral.copy(alpha = 0.35f),
                    topLeft = Offset(pad, cy - 3f),
                    size = Size(trackW, 6f),
                    cornerRadius = CornerRadius(3f, 3f),
                )

                val slDist = if (plan.validStop) plan.stopPips else 0.0
                val tpDist = if (plan.targetPips > 0.0 && plan.validTarget) plan.targetPips else 0.0
                val total = (slDist + tpDist).takeIf { it > 0.0 } ?: 1.0
                val entryFrac = when {
                    slDist > 0.0 && tpDist > 0.0 -> (slDist / total).toFloat().coerceIn(0.14f, 0.86f)
                    slDist > 0.0 -> 0.50f
                    tpDist > 0.0 -> 0.18f
                    else -> 0.50f
                }
                val entryX = pad + trackW * entryFrac

                // Risk segment (Stop -> Entry)
                if (slDist > 0.0) {
                    drawRoundRect(
                        color = lossColor.copy(alpha = 0.72f),
                        topLeft = Offset(pad, cy - 4f),
                        size = Size((entryX - pad).coerceAtLeast(4f), 8f),
                        cornerRadius = CornerRadius(4f, 4f),
                    )
                    // Stop square marker
                    drawRect(color = lossColor, topLeft = Offset(pad - 5f, cy - 5f), size = Size(10f, 10f))
                }

                // Reward segment (Entry -> Target)
                if (tpDist > 0.0) {
                    val endX = pad + trackW
                    drawRoundRect(
                        color = winColor.copy(alpha = 0.72f),
                        topLeft = Offset(entryX, cy - 4f),
                        size = Size((endX - entryX).coerceAtLeast(4f), 8f),
                        cornerRadius = CornerRadius(4f, 4f),
                    )
                    // Target triangle marker
                    val tri = Path().apply {
                        moveTo(endX + 5f, cy)
                        lineTo(endX - 5f, cy - 6f)
                        lineTo(endX - 5f, cy + 6f)
                        close()
                    }
                    drawPath(tri, color = winColor)
                }

                // Entry bar marker
                drawRoundRect(
                    color = entryColor,
                    topLeft = Offset(entryX - 2f, cy - 9f),
                    size = Size(4f, 18f),
                    cornerRadius = CornerRadius(2f, 2f),
                )
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    if (plan.validStop) "▼ $MINUS${formatTicketMoney(plan.riskCash, currency)}" else "—",
                    style = MaterialTheme.typography.bodySmall,
                    fontWeight = FontWeight.SemiBold,
                    color = if (plan.validStop) lossColor else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    "Entry ${String.format(Locale.UK, "%.${digits}f", plan.entryPrice)}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    if (plan.rewardCash > 0) "▲ +${formatTicketMoney(plan.rewardCash, currency)}" else "—",
                    style = MaterialTheme.typography.bodySmall,
                    fontWeight = FontWeight.SemiBold,
                    color = if (plan.rewardCash > 0) winColor else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun InkPanel(content: @Composable () -> Unit) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Box(Modifier.padding(14.dp)) { content() }
    }
}

@Composable
private fun QuoteDirectionTile(
    label: String,
    price: Double,
    digits: Int,
    selected: Boolean,
    tint: Color,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val parts = remember(price, digits) { MarketCatalog.formatPriceParts(price, digits) }
    val bg = if (selected) tint.copy(alpha = 0.16f) else MaterialTheme.colorScheme.surfaceContainerLow
    Surface(
        modifier = modifier
            .heightIn(min = 66.dp)
            .clip(RoundedCornerShape(Radius.panel))
            .clickable(onClick = onClick),
        color = bg,
        shape = RoundedCornerShape(Radius.panel),
        border = BorderStroke(if (selected) 1.5.dp else 1.dp, if (selected) tint else MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(vertical = 10.dp, horizontal = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                if (selected) "✓ $label" else label,
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.SemiBold,
                color = tint,
            )
            Spacer(Modifier.height(2.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Text(parts.prefix, fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(parts.bigPips, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.onSurface)
                if (parts.pipette.isNotEmpty()) {
                    Text(parts.pipette, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = tint, modifier = Modifier.padding(bottom = 5.dp))
                }
            }
        }
    }
}

@Composable
private fun DetailLine(label: String, value: String, valueColor: Color) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold, color = valueColor)
    }
}

private fun buildTicketCommand(
    symbol: String,
    isBuy: Boolean,
    orderKind: String,
    lots: Double,
    entry: Double,
    sl: Double,
    tp: Double,
    comment: String,
) = when (orderKind) {
    "limit" -> CoreCommands.pending(symbol, if (isBuy) "buy_limit" else "sell_limit", lots, entry, sl, tp, comment = comment)
    "stop" -> CoreCommands.pending(symbol, if (isBuy) "buy_stop" else "sell_stop", lots, entry, sl, tp, comment = comment)
    else -> CoreCommands.market(symbol, isBuy, lots, sl, tp, comment)
}

private fun formatTicketMoney(v: Double, currency: String): String =
    when (currency.uppercase(Locale.ROOT)) {
        "USD" -> String.format(Locale.UK, "$%,.2f", abs(v))
        "GBP" -> String.format(Locale.UK, "£%,.2f", abs(v))
        "EUR" -> String.format(Locale.UK, "€%,.2f", abs(v))
        else -> String.format(Locale.UK, "%,.2f %s", abs(v), currency).trim()
    }
