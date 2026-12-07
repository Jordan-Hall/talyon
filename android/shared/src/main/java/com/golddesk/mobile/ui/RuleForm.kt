package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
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
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.RuleAction
import com.golddesk.mobile.data.RuleDraft
import com.golddesk.mobile.data.RuleGroup
import com.golddesk.mobile.data.RuleMetric
import com.golddesk.mobile.data.RuleWho
import com.golddesk.mobile.data.RuleZone
import com.golddesk.mobile.data.RulebookWords
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

private val DAY_NAMES = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")

/** The engine's own words for a failure; never the exception's class or a stack. */
internal fun ruleErrorText(e: Exception): String {
    val text = if (e is CoreError) e.detail.ifBlank { e.error } else e.message.orEmpty()
    return text.ifBlank { "The rule could not be saved just now. Try again." }
}

/**
 * "Add a rule" for anything the English reader missed; also edits a rule when
 * [initial] is given. [onSubmit] sends the rule and throws when the engine says no.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun RuleFormSheet(
    initial: RuleDraft?,
    onDismiss: () -> Unit,
    onSubmit: suspend (JsonObject) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var draft by remember { mutableStateOf(initial ?: RuleDraft()) }
    var group by remember { mutableStateOf((initial ?: RuleDraft()).metric.group) }
    var working by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var addingStep by remember { mutableStateOf(false) }
    val problem = draft.problem()
    fun edit(next: RuleDraft) { draft = next; failure = null }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(if (initial == null) "Add a rule" else "Edit rule", style = MaterialTheme.typography.headlineSmall)

            // Live plain-English preview so non-technical traders always see exactly what the rule does.
            val preview = draft.previewLinks()
            WorkspaceCard {
                Text("Plain-English preview", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                if (preview.size > 1) ChainSpine(preview, tag = "rule-preview-chain")
                else Text(preview.first(), style = MaterialTheme.typography.bodyMedium)
            }

            SectionTitle("1. What to guard")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (g in RuleGroup.values()) FilterChip(selected = group == g, onClick = { group = g }, label = { Text(g.title, maxLines = 1) },
                    modifier = Modifier.testTag("rule-group-${g.name}"))
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (m in RuleMetric.inGroup(group)) FilterChip(selected = draft.metric == m, onClick = { edit(draft.withMetric(m)) },
                    label = { Text(m.label) }, modifier = Modifier.testTag("rule-metric-${m.key}"))
            }

            if (!draft.metric.yesNo) {
                val quick = RuleDraft.quickValues(draft.metric)
                if (quick.isNotEmpty()) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for ((lbl, raw) in quick) {
                            FilterChip(
                                selected = draft.value.trim() == raw,
                                onClick = { edit(draft.copy(value = raw)) },
                                label = { Text(lbl) },
                            )
                        }
                    }
                }
                OutlinedTextField(
                    value = draft.value, onValueChange = { edit(draft.copy(value = it.take(12))) },
                    label = { Text("Value" + draft.metric.unit.takeIf { it.isNotBlank() }?.let { " ($it)" }.orEmpty()) },
                    singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth().testTag("rule-value"),
                )
            }

            SectionTitle("2. When it applies")
            OutlinedTextField(
                value = draft.markets, onValueChange = { edit(draft.copy(markets = it.take(120))) },
                label = { Text("Markets (optional, comma separated)") }, placeholder = { Text("XAUUSD, BTCUSD") },
                singleLine = true, modifier = Modifier.fillMaxWidth().testTag("rule-markets"),
            )
            Text("Quick session & day presets", style = MaterialTheme.typography.labelLarge)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(
                    selected = draft.days == setOf(1, 2, 3, 4, 5),
                    onClick = { edit(draft.copy(days = setOf(1, 2, 3, 4, 5))) },
                    label = { Text("Weekdays") },
                )
                FilterChip(
                    selected = draft.from == "08:00" && draft.to == "13:00" && draft.zone == RuleZone.London,
                    onClick = { edit(draft.copy(from = "08:00", to = "13:00", zone = RuleZone.London)) },
                    label = { Text("London 08–13") },
                )
                FilterChip(
                    selected = draft.from == "13:00" && draft.to == "17:00" && draft.zone == RuleZone.London,
                    onClick = { edit(draft.copy(from = "13:00", to = "17:00", zone = RuleZone.London)) },
                    label = { Text("Overlap 13–17") },
                )
                FilterChip(
                    selected = draft.from == "08:00" && draft.to == "17:00" && draft.zone == RuleZone.London,
                    onClick = { edit(draft.copy(from = "08:00", to = "17:00", zone = RuleZone.London)) },
                    label = { Text("LDN+NY 08–17") },
                )
                if (draft.from.isNotBlank() || draft.to.isNotBlank() || draft.days.isNotEmpty()) {
                    FilterChip(
                        selected = false,
                        onClick = { edit(draft.copy(from = "", to = "", days = emptySet())) },
                        label = { Text("Clear") },
                    )
                }
            }
            Text("Days", style = MaterialTheme.typography.labelLarge)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                DAY_NAMES.forEachIndexed { i, name ->
                    val day = i + 1
                    FilterChip(selected = day in draft.days, onClick = { edit(draft.copy(days = if (day in draft.days) draft.days - day else draft.days + day)) },
                        label = { Text(name) }, modifier = Modifier.testTag("rule-day-$day"))
                }
            }
            Hint("No days picked means every day.")
            Text("Hours (optional)", style = MaterialTheme.typography.labelLarge)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = draft.from, onValueChange = { edit(draft.copy(from = it.take(5))) }, label = { Text("From") },
                    placeholder = { Text("09:00") }, singleLine = true, modifier = Modifier.weight(1f).testTag("rule-from"))
                OutlinedTextField(value = draft.to, onValueChange = { edit(draft.copy(to = it.take(5))) }, label = { Text("To") },
                    placeholder = { Text("17:00") }, singleLine = true, modifier = Modifier.weight(1f).testTag("rule-to"))
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (z in RuleZone.values()) FilterChip(selected = draft.zone == z, onClick = { edit(draft.copy(zone = z)) },
                    label = { Text(z.label) }, modifier = Modifier.testTag("rule-zone-${z.key}"))
            }
            Text("Whose trades", style = MaterialTheme.typography.labelLarge)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (w in RuleWho.values()) FilterChip(selected = draft.who == w, onClick = { edit(draft.copy(who = w)) },
                    label = { Text(w.label) }, modifier = Modifier.testTag("rule-who-${w.key}"))
            }

            SectionTitle("3. What happens")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (a in draft.allowedActions) FilterChip(selected = draft.action == a, onClick = { edit(draft.copy(action = a)) },
                    label = { Text(if (a == RuleAction.Pause) "Pause ${draft.pauseMinutes.ifBlank { "…" }} min" else a.label) },
                    modifier = Modifier.testTag("rule-action-${a.key}"))
            }
            if (draft.action == RuleAction.Pause) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for ((lbl, mins) in listOf("30 min" to "30", "1 hour" to "60", "2 hours" to "120", "3 hours" to "180")) {
                        FilterChip(selected = draft.pauseMinutes == mins, onClick = { edit(draft.copy(pauseMinutes = mins)) }, label = { Text(lbl) })
                    }
                }
                OutlinedTextField(
                    value = draft.pauseMinutes, onValueChange = { edit(draft.copy(pauseMinutes = it.filter(Char::isDigit).take(4))) },
                    label = { Text("Pause for (minutes)") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth().testTag("rule-pause"),
                )
            }

            if (RuleDraft.canChain(draft.metric)) {
                SectionTitle("4. Chain next steps (optional)")
                Hint("Chain escalation steps if losses continue — for example: pause first, then stop for the day, then close open trades. Resets each new trading day.")
                if (draft.steps.isNotEmpty()) {
                    ChainSpine(listOf("This rule") + draft.steps.map { RulebookWords.links("x" + it.tail()).last() }, tag = "rule-steps")
                    draft.steps.forEachIndexed { i, _ ->
                        TextButton(onClick = { edit(draft.copy(steps = draft.steps.take(i))) }, modifier = Modifier.testTag("rule-step-remove-$i")) {
                            Text(if (i == draft.steps.lastIndex) "Remove step ${i + 2}" else "Remove steps ${i + 2} to ${draft.steps.size + 1}")
                        }
                    }
                }
                if (draft.canAddStep) AddStepButton(tag = "rule-add-step") { addingStep = true }
            }
            if (addingStep) {
                StepSheet(above = draft.aboveStep(draft.steps.size), lowestDayDown = draft.lowestDayDown(draft.steps.size),
                    onDismiss = { addingStep = false }, onAdd = { edit(draft.copy(steps = draft.steps + it)); addingStep = false })
            }

            problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            failure?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = LossRed, modifier = Modifier.testTag("rule-error")) }
            BottomPrimary(if (initial == null) "Add the rule" else "Save the change", enabled = problem == null && !working, tag = "rule-save") {
                working = true
                scope.launch {
                    try {
                        onSubmit(draft.toJson())
                        onDismiss()
                    } catch (e: CancellationException) { throw e } catch (e: Exception) { failure = ruleErrorText(e) }
                    finally { working = false }
                }
            }
            Hint("Within its first 24 hours a change applies at once. After that, it takes 24 hours.")
        }
    }
}
