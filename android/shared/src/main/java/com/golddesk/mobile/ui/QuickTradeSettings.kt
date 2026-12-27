package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.OrderSize
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.data.TypedNumber

/** The saved size for its box: empty when it is not to be used. */
private fun shown(d: QuickTradeDefaults, spec: CoreSpec?): String = d.forMarket(spec).lots.let { if (it > 0) it.toString() else "" }

/** Saves only local preferences; never starts an engine or contacts the broker. */
@Composable
fun QuickTradeSettings(prefs: Prefs, symbol: String, label: String = symbol, switches: Boolean = true, spec: CoreSpec? = null, onSaved: () -> Unit = {}) {
    val initial = remember(symbol) { prefs.quickTrade(symbol) }
    var mode by remember(symbol) { mutableStateOf(initial.mode) }
    var lots by remember(symbol) { mutableStateOf(shown(initial, spec)) }
    // The size the box started with, until another is typed.
    var kept by remember(symbol) { mutableStateOf<QuickTradeDefaults?>(initial) }
    var risk by remember(symbol) { mutableStateOf(initial.riskPct.toString()) }
    var cash by remember(symbol) { mutableStateOf(initial.riskCash.toString()) }
    var unit by remember(symbol) { mutableStateOf(initial.distanceUnit) }
    var stop by remember(symbol) { mutableStateOf(initial.stopDistance.toString()) }
    var target by remember(symbol) { mutableStateOf(initial.targetDistance.toString()) }
    var oneClick by remember { mutableStateOf(prefs.oneClick) }
    var askOneClick by remember { mutableStateOf(false) }
    var protection by remember { mutableStateOf(prefs.quickTradeProtection) }
    var useGlobal by remember(symbol) { mutableStateOf(symbol != "GLOBAL" && !prefs.hasQuickTradeOverride(symbol)) }
    var saved by remember(symbol) { mutableStateOf(false) }
    val base = kept?.forMarket(spec)
    val value = QuickTradeDefaults(mode, base?.lots ?: TypedNumber.read(lots) ?: 0.0, TypedNumber.read(risk) ?: 0.0,
        TypedNumber.read(cash) ?: 0.0, unit, stop.toDoubleOrNull() ?: 0.0, target.toDoubleOrNull() ?: Double.NaN, lotsSet = base?.lotsSet ?: true, lotsWere = base?.lotsWere ?: 0.0)
    val cleared = value.clearedWords(spec)
    val sizeProblem = if (mode == "lots" && spec != null) OrderSize.problem(value.lots, spec) else null
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (switches) Text("Quick trade · $label", style = MaterialTheme.typography.titleMedium)
        if (switches) ToggleRow("1-click trading", "Buy and Sell on the chart send at once, with no confirmation. A stop and target can be added either way. Applies to every market.", oneClick) {
            if (it) askOneClick = true else oneClick = false
            saved = false
        }
        if (askOneClick) OneClickDialog("", null, onYes = { oneClick = true; askOneClick = false }, onNo = { askOneClick = false })
        if (switches) ToggleRow("Add a stop and target to quick trades", "Off: they go with no stop or target. On: they use the distances below.", protection) {
            protection = it; saved = false
        }
        if (symbol != "GLOBAL") ToggleRow("Use the sizing for every market", "Turn off to size $label on its own.", useGlobal) {
            useGlobal = it; saved = false
            if (it) {
                val global = prefs.quickTrade("GLOBAL")
                mode = global.mode; kept = global; lots = shown(global, spec); risk = global.riskPct.toString(); cash = global.riskCash.toString()
                unit = global.distanceUnit; stop = global.stopDistance.toString(); target = global.targetDistance.toString()
            }
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((key, label) in listOf("lots" to "Fixed lots", "percent" to "Risk %", "cash" to "Cash risk")) {
                FilterChip(selected = mode == key, onClick = { mode = key; useGlobal = false; saved = false }, label = { Text(label) })
            }
        }
        OutlinedTextField(
            value = when (mode) { "percent" -> risk; "cash" -> cash; else -> lots },
            onValueChange = { when (mode) { "percent" -> risk = it; "cash" -> cash = it; else -> { lots = it; kept = null } }; useGlobal = false; saved = false },
            label = { Text(when (mode) { "percent" -> "Risk (% of equity)"; "cash" -> "Risk (account currency)"; else -> "Lot size" }) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth(),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = unit == "pips", onClick = { unit = "pips"; useGlobal = false; saved = false }, label = { Text("Distances in pips") })
            FilterChip(selected = unit == "price", onClick = { unit = "price"; useGlobal = false; saved = false }, label = { Text("Price movement") })
        }
        OutlinedTextField(stop, { stop = it; useGlobal = false; saved = false }, label = { Text(if (protection) "Stop distance" else "Stop distance (not used)") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(target, { target = it; useGlobal = false; saved = false }, label = { Text(if (protection) "Target distance (0 for none)" else "Target distance (not used)") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth())
        Explain(title = "Distances", words = if (unit == "price") "A distance from entry, not a stop price: 5 puts the stop 5 below a buy."
            else "Distances use this market’s broker pip size. Risk sizing is before fees.")
        Button(onClick = {
            if (useGlobal && symbol != "GLOBAL") prefs.clearQuickTradeOverride(symbol) else prefs.saveQuickTrade(symbol, value)
            if (switches) { if (oneClick != prefs.oneClick) prefs.oneClick = oneClick; prefs.quickTradeProtection = protection }; saved = true; onSaved()
        },
            enabled = value.valid && sizeProblem == null, modifier = Modifier.fillMaxWidth()) { Text(if (saved) "Saved" else "Save quick trade") }
        if (cleared != null || sizeProblem != null) Text("${cleared ?: sizeProblem}.", color = WarnAmber)
        else if (!value.valid) Text("Enter a size and a stop distance above zero; the target may be zero.", color = WarnAmber)
    }
}
