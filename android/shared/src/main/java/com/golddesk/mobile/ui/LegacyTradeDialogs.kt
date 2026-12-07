package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import com.golddesk.mobile.trading.TradeMath

/** Compatibility for chart callers; invalid text never silently removes protection. */
@Composable
fun EditStopsDialog(title: String, spec: CoreSpec, price: Double?, sl: Double, tp: Double,
                    onDismiss: () -> Unit, onApply: (Double?, Double, Double) -> Unit) {
    // Key on `title` (ticket) so live broker ticks never wipe out in-progress SL/TP edits.
    // Both Stop and Target start enabled so the trader can set or change SL and TP together.
    var p by remember(title) { mutableStateOf(price?.let { TradeMath.format(it) }.orEmpty()) }
    var s by remember(title) { mutableStateOf(if (sl > 0) TradeMath.format(sl) else "") }
    var t by remember(title) { mutableStateOf(if (tp > 0) TradeMath.format(tp) else "") }
    var removeS by remember(title) { mutableStateOf(false) }
    var removeT by remember(title) { mutableStateOf(false) }
    val allowZeroS = removeS || (s.isBlank() && sl <= 0)
    val allowZeroT = removeT || (t.isBlank() && tp <= 0)
    val parsed = runCatching {
        Triple(
            if (price == null) null else TradeMath.price(p, spec.tickSize, false),
            TradeMath.price(if (removeS) "" else s, spec.tickSize, allowZeroS),
            TradeMath.price(if (removeT) "" else t, spec.tickSize, allowZeroT),
        )
    }
    AlertDialog(onDismissRequest = onDismiss, title = { Text(title) }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (price != null) OutlinedTextField(p, { p = it }, label = { Text("Entry price") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
            OutlinedTextField(
                value = s,
                onValueChange = { s = it; if (it.isNotBlank()) removeS = false },
                label = { Text("Stop (SL)") },
                placeholder = { Text("Enter stop price") },
                enabled = !removeS,
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            )
            if (sl > 0 || price != null) {
                Row { Text("Remove stop", Modifier.weight(1f)); Switch(removeS, { removeS = it }) }
            }
            OutlinedTextField(
                value = t,
                onValueChange = { t = it; if (it.isNotBlank()) removeT = false },
                label = { Text("Target (TP)") },
                placeholder = { Text("Enter target price") },
                enabled = !removeT,
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            )
            if (tp > 0 || price != null) {
                Row { Text("Remove target", Modifier.weight(1f)); Switch(removeT, { removeT = it }) }
            }
            if (parsed.isFailure) Text(parsed.exceptionOrNull()?.message.orEmpty(), color = MaterialTheme.colorScheme.error)
        }
    }, confirmButton = { Button(enabled = parsed.isSuccess, onClick = { parsed.getOrNull()?.let { onApply(it.first, it.second, it.third) } }) { Text(if (price != null) "Save order" else "Save stop and target") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Keep it as it is") } })
}

@Composable
fun PartialCloseDialog(position: CorePosition, spec: CoreSpec, currency: String,
                       onDismiss: () -> Unit, onClose: (Double) -> Unit) {
    val limits = spec.tradeLimits()
    var text by remember(position.ticket, position.volume) { mutableStateOf(TradeMath.fraction(position.volume, 50, limits)?.close?.let { TradeMath.format(it) }.orEmpty()) }
    val split = runCatching { TradeMath.split(position.volume, TradeMath.parse(text), limits) }
    AlertDialog(onDismissRequest = onDismiss, title = { Text("Close part of this position · ${marketName(position.symbol)}") }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                listOf(25, 50, 75).forEach { pct ->
                    val option = TradeMath.fraction(position.volume, pct, limits)
                    TextButton(enabled = option != null, onClick = { text = TradeMath.format(option!!.close) }) { Text("$pct%") }
                }
            }
            OutlinedTextField(text, { text = it }, label = { Text("Lots to close") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
            split.getOrNull()?.let {
                Text("Leave ${TradeMath.format(it.remaining)} lots open")
                Text("Indicative P&L ${Money.format(position.net * it.close / position.volume, currency, signed = true)}; execution costs and prices may change.")
            }
            if (split.isFailure) Text(split.exceptionOrNull()?.message.orEmpty(), color = MaterialTheme.colorScheme.error)
        }
    }, confirmButton = { Button(enabled = split.isSuccess, onClick = { split.getOrNull()?.let { onClose(it.close) } }) { Text("Confirm partial close") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Keep it as it is") } })
}
