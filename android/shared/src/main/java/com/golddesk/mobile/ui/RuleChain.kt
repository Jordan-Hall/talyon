package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.RuleAction
import com.golddesk.mobile.data.StepDraft
import com.golddesk.mobile.data.StepTrigger

/**
 * A rule with steps, link by link: numbered circles on one vertical line. With [fired] (today's progress) the links
 * that have happened are filled, the next one is armed (outlined in the accent) and the rest are grey. Without it
 * (a rule being read back, not yet in the book) every link is drawn the same.
 */
@Composable
internal fun ChainSpine(links: List<String>, fired: Int? = null, tag: String = "chain") {
    val accent = MaterialTheme.colorScheme.primary
    val grey = MaterialTheme.colorScheme.outline
    Column(Modifier.fillMaxWidth().testTag(tag)) {
        links.forEachIndexed { i, line ->
            val done = fired != null && i < fired
            val armed = fired != null && i == fired
            val ring = if (fired == null || done || armed) accent else grey
            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
                Column(Modifier.width(28.dp).fillMaxHeight(), horizontalAlignment = Alignment.CenterHorizontally) {
                    Box(
                        Modifier.size(24.dp)
                            .background(if (done) accent else MaterialTheme.colorScheme.surface, CircleShape)
                            .border(BorderStroke(if (armed) 2.dp else 1.dp, ring), CircleShape)
                            .testTag("$tag-link-$i-${if (done) "fired" else if (armed) "armed" else "waiting"}"),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("${i + 1}", style = MaterialTheme.typography.labelMedium,
                            color = if (done) MaterialTheme.colorScheme.onPrimary else ring)
                    }
                    if (i < links.lastIndex) Box(Modifier.width(2.dp).weight(1f).background(grey.copy(alpha = 0.6f)))
                }
                Text(line, style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.weight(1f).padding(start = Space.s, top = 2.dp, bottom = if (i < links.lastIndex) Space.m else 0.dp))
            }
        }
    }
}

/** "Add a step", under the last link of a spine. */
@Composable
internal fun AddStepButton(tag: String = "chain-add-step", onClick: () -> Unit) {
    OutlinedButton(onClick = onClick, modifier = Modifier.padding(start = 28.dp + Space.s).testTag(tag)) { Text("Add a step") }
}

/**
 * Adds one step under the step above, which does [above]. Only the triggers and actions that can follow it are
 * offered, so a step that could never happen cannot be built. [lowestDayDown] is the deepest "day is down" % already
 * in the rule: a later one must be deeper.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun StepSheet(above: RuleAction, lowestDayDown: Double?, onDismiss: () -> Unit, onAdd: (StepDraft) -> Unit) {
    var step by remember { mutableStateOf(StepDraft.after(above)) }
    val triggers = StepDraft.triggersAfter(above)
    val actions = StepDraft.actionsFor(above, step.trigger)
    val problem = step.problem(above, lowestDayDown)
    fun pick(t: StepTrigger) {
        val acts = StepDraft.actionsFor(above, t)
        step = step.copy(trigger = t, value = if (t == StepTrigger.MoreLosses) "1" else "", action = if (step.action in acts) step.action else acts.first())
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("step-sheet"),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text("Add a step", style = MaterialTheme.typography.headlineSmall)
            Hint("It can only happen after the step above it. Every step starts over at the next trading day.")
            SectionTitle("If this happens next")
            for (t in triggers) StepChoice(t.label, step.trigger == t, "step-trigger-${t.name}") { pick(t) }
            when (step.trigger) {
                StepTrigger.MoreLosses -> {
                    OutlinedTextField(
                        value = step.value, onValueChange = { step = step.copy(value = it.take(2)) }, label = { Text("More losses after the step above") },
                        singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.fillMaxWidth().testTag("step-value"),
                    )
                }
                StepTrigger.DayDown -> {
                    OutlinedTextField(
                        value = step.value, onValueChange = { step = step.copy(value = it.take(6)) }, label = { Text("The day is down by (%)") },
                        singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.fillMaxWidth().testTag("step-value"),
                    )
                }
                StepTrigger.StraightAfter -> {}
            }
            SectionTitle("Do this")
            for (a in actions) StepChoice(stepActionWords(a), step.action == a, "step-action-${a.key}") { step = step.copy(action = a) }
            if (step.action == RuleAction.Pause) {
                OutlinedTextField(
                    value = step.pauseMinutes, onValueChange = { step = step.copy(pauseMinutes = it.take(4)) }, label = { Text("Minutes") },
                    singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth().testTag("step-minutes"),
                )
            }
            if (step.trigger == StepTrigger.MoreLosses) {
                SectionTitle("On")
                StepChoice("Same day", step.sameDay, "step-same-day") { step = step.copy(sameDay = true) }
                StepChoice("Any time", !step.sameDay, "step-any-time") { step = step.copy(sameDay = false) }
            }
            problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = WarnAmber, modifier = Modifier.testTag("step-problem")) }
            BottomPrimary("Add this step", enabled = problem == null, tag = "step-add") { onAdd(step) }
        }
    }
}

/** The action as a choice in the step sheet. */
internal fun stepActionWords(a: RuleAction): String = when (a) {
    RuleAction.Pause -> "Pause trading"
    RuleAction.StopForDay -> "Stop all trading for the day"
    RuleAction.CloseTrades -> "Close all trades"
    RuleAction.Refuse -> "Refuse new trades"
}

@Composable
private fun StepChoice(label: String, selected: Boolean, tag: String, onClick: () -> Unit) {
    FilterChip(selected = selected, onClick = onClick, label = { Text(label) }, modifier = Modifier.fillMaxWidth().testTag(tag))
}
