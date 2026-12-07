package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.DeskApi
import com.golddesk.mobile.data.SymbolState
import com.golddesk.mobile.data.TradePreview
import com.golddesk.mobile.data.TradeRequest
import kotlinx.coroutines.launch

@Composable
fun TradeScreen(
    api: DeskApi?,
    symbol: String,
    state: SymbolState?,
    /** Live bid/ask from the bridge, when one is configured. Falls back to [state]. */
    livePrice: Pair<Double, Double>? = null,
    defaultRiskPct: Double,
    contentPadding: PaddingValues,
    onRiskPctChanged: (Double) -> Unit,
    onDone: () -> Unit,
    onError: (Throwable) -> Unit,
) {
    val scope = rememberCoroutineScope()

    var side by remember { mutableStateOf("BUY") }
    var orderType by remember { mutableStateOf("market") }
    var risk by remember { mutableStateOf(defaultRiskPct.toString()) }
    var stop by remember { mutableStateOf("") }
    var target by remember { mutableStateOf("") }
    var entry by remember { mutableStateOf("") }

    // A preview is only valid for the inputs it was built from. Any edit
    // discards it so the confirm button can never submit a stale token.
    var preview by remember { mutableStateOf<TradePreview?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun invalidate() { preview = null }

    // Prefer the streamed price; the desk snapshot is the fallback.
    val bid = livePrice?.first ?: state?.bid ?: 0.0
    val ask = livePrice?.second ?: state?.ask ?: 0.0
    val reference = if (orderType == "limit") entry.toDoubleOrNull() ?: 0.0 else if (side == "BUY") ask else bid

    val stopValue = stop.toDoubleOrNull()
    val stopOnCorrectSide = stopValue != null && reference > 0 &&
        (if (side == "BUY") stopValue < reference else stopValue > reference)
    val targetValue = target.toDoubleOrNull() ?: 0.0
    val targetOk = target.isBlank() ||
        (if (side == "BUY") targetValue > reference else targetValue in 0.0..reference && targetValue > 0)
    val riskValue = risk.toDoubleOrNull()
    val riskOk = riskValue != null && riskValue > 0 && riskValue <= 10
    val entryOk = orderType == "market" || (entry.toDoubleOrNull() ?: 0.0) > 0

    val rewardRisk: Double? = if (stopOnCorrectSide && targetValue > 0 && stopValue != null) {
        val r = kotlin.math.abs(reference - stopValue)
        if (r > 0) kotlin.math.abs(targetValue - reference) / r else null
    } else null

    val canPreview = api != null && state?.connected == true && stopOnCorrectSide && targetOk && riskOk && entryOk && !busy

    fun request(token: String? = null) = TradeRequest(
        symbol = symbol,
        side = side,
        orderType = orderType,
        riskPct = riskValue ?: 0.0,
        stopLoss = stopValue ?: 0.0,
        takeProfit = targetValue,
        entryPrice = if (orderType == "limit") entry.toDoubleOrNull() else null,
        previewToken = token,
    )

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(contentPadding)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row {
            Text("Trade $symbol", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
            TextButton(onClick = onDone) { Text("Back") }
        }

        Text(
            "Bid ${price(bid, symbol)}   Ask ${price(ask, symbol)}" +
                if (livePrice != null) "   · live" else "",
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            SegmentedButton(
                selected = side == "BUY",
                onClick = { side = "BUY"; invalidate() },
                shape = SegmentedButtonDefaults.itemShape(0, 2),
                colors = SegmentedButtonDefaults.colors(activeContainerColor = ProfitGreen.copy(alpha = 0.25f)),
            ) { Text("Buy") }
            SegmentedButton(
                selected = side == "SELL",
                onClick = { side = "SELL"; invalidate() },
                shape = SegmentedButtonDefaults.itemShape(1, 2),
                colors = SegmentedButtonDefaults.colors(activeContainerColor = LossRed.copy(alpha = 0.25f)),
            ) { Text("Sell") }
        }

        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            SegmentedButton(
                selected = orderType == "market",
                onClick = { orderType = "market"; invalidate() },
                shape = SegmentedButtonDefaults.itemShape(0, 2),
            ) { Text("Market") }
            SegmentedButton(
                selected = orderType == "limit",
                onClick = { orderType = "limit"; invalidate() },
                shape = SegmentedButtonDefaults.itemShape(1, 2),
            ) { Text("Limit") }
        }

        if (orderType == "limit") {
            NumberField(entry, { entry = it; invalidate() }, "Entry price", !entryOk)
        }

        NumberField(
            stop, { stop = it; invalidate() }, "Stop loss",
            isError = stop.isNotBlank() && !stopOnCorrectSide,
            support = if (stop.isNotBlank() && !stopOnCorrectSide) {
                "Stop must be ${if (side == "BUY") "below" else "above"} ${price(reference, symbol)}"
            } else null,
        )
        NumberField(
            target, { target = it; invalidate() }, "Take profit (optional)",
            isError = target.isNotBlank() && !targetOk,
            support = rewardRisk?.let { "${fmt(it, 2)}R reward to risk" },
        )
        NumberField(
            risk,
            { risk = it; invalidate(); it.toDoubleOrNull()?.let(onRiskPctChanged) },
            "Risk (% of equity)",
            isError = risk.isNotBlank() && !riskOk,
            support = "The desk sizes the position from this and the stop.",
        )

        val current = preview
        if (current == null) {
            Button(
                onClick = {
                    val client = api ?: return@Button
                    busy = true
                    scope.launch {
                        runCatching { client.preview(request()) }
                            .onSuccess { preview = it }
                            .onFailure(onError)
                        busy = false
                    }
                },
                enabled = canPreview,
                modifier = Modifier.fillMaxWidth(),
            ) { Text(if (busy) "Pricing…" else "Preview") }
        } else {
            Card(
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Desk agreed", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                    Text("Size  ${fmt(current.volume, 2)} lots")
                    Text("Risk  ${fmt(current.riskCash, 2)} of ${fmt(current.equity, 2)} equity")
                    Text("Open risk after  ${fmt(current.portfolioRiskCash, 2)}")
                    Text(
                        "Quoted ${price(current.bid, symbol)} / ${price(current.ask, symbol)} · snapshot ${current.snapshotSeq}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedButton(onClick = { invalidate() }, modifier = Modifier.weight(1f)) { Text("Edit") }
                Button(
                    onClick = {
                        val client = api ?: return@Button
                        busy = true
                        scope.launch {
                            runCatching { client.trade(request(current.previewToken)) }
                                .onSuccess { onDone() }
                                .onFailure { onError(it); invalidate() }
                            busy = false
                        }
                    },
                    enabled = !busy,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = if (side == "BUY") ProfitGreen else LossRed,
                    ),
                    modifier = Modifier.weight(2f),
                ) { Text(if (busy) "Sending…" else "$side ${fmt(current.volume, 2)} $symbol", fontWeight = FontWeight.Bold) }
            }
        }

        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun NumberField(
    value: String,
    onChange: (String) -> Unit,
    label: String,
    isError: Boolean,
    support: String? = null,
) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        singleLine = true,
        isError = isError,
        supportingText = support?.let { { Text(it) } },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        modifier = Modifier.fillMaxWidth(),
    )
}
