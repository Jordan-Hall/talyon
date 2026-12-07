package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.PartialLines
import java.util.Locale

/** A position or pending order a partial can be added to from the chart. */
data class PartTarget(val ticket: Long, val isOrder: Boolean, val buy: Boolean, val entry: Double, val volume: Double, val label: String)

/**
 * "Take part here", from the chart's long-press bar: which trade (when there
 * are several), what share to close at this price, and whether the stop moves
 * to the entry after the first one. [problem] says why a choice cannot be saved.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TakePartSheet(
    targets: List<PartTarget>,
    price: Double,
    digits: Int,
    problem: (PartTarget, Double) -> String?,
    breakevenOf: (PartTarget) -> Boolean,
    onSave: (PartTarget, Double, Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    var chosen by remember { mutableStateOf(targets.firstOrNull()) }
    var pct by remember { mutableStateOf(50.0) }
    var custom by remember { mutableStateOf(false) }
    var breakeven by remember { mutableStateOf(chosen?.let(breakevenOf) ?: true) }
    val trade = chosen
    val why = trade?.let { problem(it, pct) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("take-part-sheet"),
            verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text("Take part at " + String.format(Locale.UK, "%.${digits}f", price), style = MaterialTheme.typography.headlineSmall)
            if (targets.size > 1) {
                SectionTitle("Which trade")
                for (t in targets) FilterChip(selected = t == trade, onClick = { chosen = t; breakeven = breakevenOf(t) }, label = { Text(t.label) }, modifier = Modifier.fillMaxWidth())
            } else trade?.let { Hint(it.label) }
            SectionTitle("Close")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (p in listOf(25.0, 50.0, 75.0)) FilterChip(selected = !custom && pct == p, onClick = { custom = false; pct = p }, label = { Text("${p.toInt()}%") })
                FilterChip(selected = custom, onClick = { custom = true }, label = { Text("Custom") })
            }
            if (custom) StepperLine("Share to close", pct, 5.0, 5.0, 90.0, unit = "%") { pct = it }
            SwitchLine("Stop to entry after the first", "Once the first partial is taken, the rest of the trade cannot lose.", breakeven) { breakeven = it }
            Hint(PartialLines.NOTE)
            why?.let { Text(Glyph.UP + " " + it, style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
            BottomPrimary("Save partial", enabled = trade != null && why == null, tag = "take-part-save") { trade?.let { onSave(it, pct, breakeven) } }
        }
    }
}
