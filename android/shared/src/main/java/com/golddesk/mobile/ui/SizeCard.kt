package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.AdviserAnswer
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.SizeBoxes
import com.golddesk.mobile.data.TypedNumber
import com.golddesk.mobile.engine.EdgeAiEngine
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * "How many lots fit my risk?", from the account's own figures and boxes the trader fills in. Code works it out when they
 * press, and it says a size only when every box it needs is filled. Nothing here sends an order.
 *
 * [onUse] opens the ticket with this size and a stop that far away, for the trader to look at and send or not.
 */
@Composable
internal fun SizeCard(
    session: CoreSession?,
    symbol: String?,
    savedRiskPct: Double?,
    stopDistance: Double? = null,
    onUse: ((buy: Boolean, lots: Double, stopPips: Double) -> Unit)? = null,
    ask: suspend (kotlinx.serialization.json.JsonObject) -> AdviserAnswer = { EdgeAiEngine.adviser(it) },
) {
    val state = session?.state
    val account = session?.accountKey
    var boxes by remember(account, symbol) { mutableStateOf(SizeBoxes.of(state, symbol, savedRiskPct, stopDistance)) }
    var answer by remember(account, symbol) { mutableStateOf<AdviserAnswer?>(null) }
    var rules by remember(account, symbol) { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    // An answer stands for the figures it was worked out from, and for no others.
    val edit = { b: SizeBoxes -> boxes = b; answer = null; rules = null; problem = null }

    Card(Modifier.fillMaxWidth().testTag("size-card")) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(if (symbol == null) "Work out a size" else "Work out a size for $symbol", style = MaterialTheme.typography.titleMedium)
            Text(
                if (state == null) "Fill in your own figures. Nothing is made up for you." else "Check these. What the app knows is filled in; the rest is yours to fill in.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            @Composable fun box(key: String, label: String, value: String, change: (String) -> SizeBoxes) = OutlinedTextField(
                value, { edit(change(it)) }, label = { Text(label) }, singleLine = true, isError = answer?.empty?.contains(key) == true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth().testTag("size-$key"),
            )
            val money = state?.currency?.takeIf { it.isNotBlank() }?.let { " ($it)" }.orEmpty()
            box("equity", "Money in the account$money", boxes.equity) { boxes.copy(equity = it) }
            box("risk_pct", "Most to risk on this trade (%)", boxes.riskPct) { boxes.copy(riskPct = it) }
            box("stop_pips", "Distance to the stop (pips)", boxes.stopPips) { boxes.copy(stopPips = it) }
            box("pip_value", "One lot makes or loses, per pip$money", boxes.pipValue) { boxes.copy(pipValue = it) }
            Button(
                onClick = {
                    busy = true; problem = null
                    scope.launch {
                        try { answer = ask(boxes.form(SizeBoxes.terms(session?.state, symbol, symbol?.let { session?.quotes?.get(it) }))) }
                        catch (e: CancellationException) { throw e }
                        catch (e: Exception) { problem = e.message ?: "It could not be worked out." }
                        busy = false
                    }
                },
                enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) { Text(if (busy) "Working it out…" else "Work it out") }
            answer?.decision?.let { d ->
                Text(d.sentence, color = if (d.verdict == "BLOCK") MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface, modifier = Modifier.testTag("size-answer"))
                if (d.allowed) Text(
                    "Today's spread is counted when the app knows it. Commission isn't, and a price jump can take the loss past your stop.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                val lots = d.numbers["lots"]
                val stop = TypedNumber.read(boxes.stopPips)
                if (d.allowed && onUse != null && lots != null && lots > 0 && stop != null && symbol != null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (buy in listOf(true, false)) OutlinedButton(onClick = { onUse(buy, lots, stop) }, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text(if (buy) "Use on a buy ticket" else "Use on a sell ticket") }
                    }
                    Text("This opens the ticket filled in. Nothing is sent.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (session?.paper == null && session != null) for (buy in listOf(true, false)) OutlinedButton(
                        onClick = {
                            scope.launch {
                                rules = try { "${if (buy) "Buy" else "Sell"}: ${session.client.ruleAdvice(symbol, buy, lots, stop * (session.state?.specs?.get(symbol)?.pipSize ?: 0.0)).sentence}" }
                                catch (e: CancellationException) { throw e }
                                catch (_: Exception) { "Your saved rules could not be read. The ticket checks them again before anything is sent." }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) { Text(if (buy) "Check a buy against my rules" else "Check a sell against my rules") }
                    rules?.let { Text(it, modifier = Modifier.testTag("size-rules")) }
                }
            }
            problem?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        }
    }
}
