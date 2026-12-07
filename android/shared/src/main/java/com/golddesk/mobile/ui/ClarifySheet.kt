package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import com.golddesk.mobile.data.RuleDraft
import com.golddesk.mobile.data.RulebookWords
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

private const val NO_SAVE = "Nothing is saved until you tap Add this rule."

/**
 * "Help me set this one up": the engine asks short follow-up questions about a rule sentence it could not read, one at a
 * time, and the user answers with taps (or a number). It ends on the engine's own read-back; only the user's tap on
 * "Add this rule" saves anything. The user always picks the kind of rule: nothing here is a guess.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ClarifySheet(
    sentence: String,
    onClarify: suspend (String, JsonObject) -> String,
    /** "Something else": the existing form, with the sentence as its note. */
    onForm: () -> Unit,
    /** Adds the confirmed rule; throws the engine's refusal. */
    onAdd: suspend (JsonObject) -> Unit,
    onDismiss: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var answers by remember { mutableStateOf(ClarifyAnswers()) }
    var step by remember { mutableStateOf<ClarifyStep?>(null) }
    var failed by remember { mutableStateOf(false) }
    var retry by remember { mutableStateOf(0) }
    var adding by remember { mutableStateOf(false) }
    var addFailure by remember { mutableStateOf<String?>(null) }
    val log = remember { mutableStateListOf<ClarifyTurn>() }

    LaunchedEffect(answers, retry) {
        step = null
        failed = false
        try {
            step = ClarifyModels.parse(onClarify(sentence, answers.toJson()))
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            failed = true
        }
    }

    fun choose(question: String, said: String, next: ClarifyAnswers) {
        log.add(ClarifyTurn(question, said))
        answers = next
    }
    fun startAgain() { log.clear(); answers = ClarifyAnswers(); addFailure = null }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("clarify-sheet"),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text("Set up this rule", style = MaterialTheme.typography.headlineSmall)
            Hint("“$sentence”")
            for ((i, line) in ClarifyModels.turns(log.toList()).withIndex()) {
                Text(
                    line, style = MaterialTheme.typography.bodySmall,
                    color = if (i % 2 == 0) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary,
                    modifier = Modifier.testTag("clarify-turn-$i"),
                )
            }
            if (failed) {
                Text(ClarifyModels.FAILED, style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
                ActionButton("Try again", Modifier.fillMaxWidth(), tag = "clarify-retry") { retry += 1 }
                ActionButton("Add it with the form", Modifier.fillMaxWidth(), tag = "clarify-form") { onForm() }
            }
            when (val s = step) {
                null -> if (!failed) Hint("Working it out…")
                is ClarifyStep.AskKind -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    val likely = ClarifyModels.likely(s.options)
                    if (likely.isNotEmpty()) {
                        SectionTitle("Most likely")
                        for (k in likely) Choice(k.label, "clarify-kind-${k.metric}") { choose(s.question, k.label, answers.copy(metric = k.metric)) }
                    }
                    for ((group, kinds) in ClarifyModels.groups(s.options)) {
                        SectionTitle(group)
                        for (k in kinds) Choice(k.label, "clarify-kind-${k.metric}") { choose(s.question, k.label, answers.copy(metric = k.metric)) }
                    }
                    SectionTitle("None of these")
                    Choice(s.otherLabel, "clarify-other") { onForm() }
                }
                is ClarifyStep.AskValue -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    if (s.choices.isNotEmpty()) {
                        for (c in s.choices) {
                            val words = ClarifyModels.num(c)
                            Choice("$words ${s.unit}", "clarify-value-$words") { choose(s.question, "$words ${s.unit}", answers.copy(value = words)) }
                        }
                    } else {
                        var typed by remember(s) { mutableStateOf("") }
                        val problem = ClarifyModels.valueProblem(s, typed)
                        OutlinedTextField(
                            value = typed, onValueChange = { typed = it.take(12) },
                            label = { Text(s.unit) }, singleLine = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            isError = typed.isNotBlank() && problem != null,
                            supportingText = { if (typed.isNotBlank() && problem != null) Text(problem) },
                            modifier = Modifier.fillMaxWidth().testTag("clarify-value"),
                        )
                        BottomPrimary("Next", enabled = typed.isNotBlank() && problem == null, tag = "clarify-value-next") {
                            val said = typed.trim()
                            choose(s.question, "$said ${s.unit}".trim(), answers.copy(value = said))
                        }
                    }
                }
                is ClarifyStep.AskMarkets -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    var picked by remember(s) { mutableStateOf(listOf<String>()) }
                    Choice("Every market", "clarify-markets-all") { choose(s.question, "Every market", answers.copy(symbols = emptyList())) }
                    for (m in s.options) {
                        Choice(m, "clarify-market-$m", selected = m in picked) { picked = if (m in picked) picked - m else picked + m }
                    }
                    BottomPrimary("Use these markets", enabled = picked.isNotEmpty(), tag = "clarify-markets-next") {
                        choose(s.question, ClarifyModels.marketsWords(picked), answers.copy(symbols = picked))
                    }
                }
                is ClarifyStep.AskWhen -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    var days by remember(s) { mutableStateOf(listOf<Int>()) }
                    var from by remember(s) { mutableStateOf("") }
                    var to by remember(s) { mutableStateOf("") }
                    var zone by remember(s) { mutableStateOf("fixed") }
                    Choice("Always", "clarify-when-always") { choose(s.question, "Always", answers.copy(days = emptyList(), hours = null)) }
                    Choice("Weekdays", "clarify-when-weekdays") { choose(s.question, "Weekdays", answers.copy(days = ClarifyModels.WEEKDAYS, hours = null)) }
                    SectionTitle("Or pick days and hours")
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        for ((label, n) in ClarifyModels.DAYS) {
                            FilterChip(selected = n in days, onClick = { days = if (n in days) days - n else days + n }, label = { Text(label) },
                                modifier = Modifier.weight(1f).testTag("clarify-day-$n"))
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        OutlinedTextField(value = from, onValueChange = { from = it.take(8) }, label = { Text("From, like 8am") }, singleLine = true,
                            modifier = Modifier.weight(1f).testTag("clarify-from"))
                        OutlinedTextField(value = to, onValueChange = { to = it.take(8) }, label = { Text("To, like 5pm") }, singleLine = true,
                            modifier = Modifier.weight(1f).testTag("clarify-to"))
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        for ((label, z) in ClarifyModels.ZONES) {
                            FilterChip(selected = zone == z, onClick = { zone = z }, label = { Text(label) }, modifier = Modifier.weight(1f).testTag("clarify-zone-$z"))
                        }
                    }
                    val hours = if (from.isNotBlank() && to.isNotBlank()) ClarifyHours(from.trim(), to.trim(), zone) else null
                    BottomPrimary("Use what I picked", enabled = days.isNotEmpty() || hours != null, tag = "clarify-when-next") {
                        val chosen = days.sorted()
                        choose(s.question, ClarifyModels.whenWords(chosen, hours), answers.copy(days = chosen, hours = hours))
                    }
                }
                is ClarifyStep.AskWho -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    for ((label, who) in ClarifyModels.WHO) Choice(label, "clarify-who-$who") { choose(s.question, label, answers.copy(who = who)) }
                }
                is ClarifyStep.AskAction -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    for ((i, o) in s.options.withIndex()) Choice(o.label, "clarify-action-$i") { choose(s.question, o.label, answers.copy(action = o.action)) }
                }
                is ClarifyStep.AskSameDay -> {
                    Text(s.question, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("clarify-question"))
                    for (o in s.options) Choice(o.label, "clarify-same-day-${o.sameDay}") { choose(s.question, o.label, answers.copy(sameDay = o.sameDay)) }
                }
                is ClarifyStep.Confirm -> {
                    // "Add a step" puts a step under the last link here, before anything is saved.
                    var rule by remember(s) { mutableStateOf(s.rule) }
                    var readBack by remember(s) { mutableStateOf(s.readBack) }
                    var stepping by remember(s) { mutableStateOf(false) }
                    val above = RuleDraft.lastAction(rule)
                    if (stepping && above != null) {
                        StepSheet(above = above, lowestDayDown = RuleDraft.lowestDayDown(rule), onDismiss = { stepping = false }, onAdd = { step ->
                            rule = RuleDraft.withStep(rule, step)
                            readBack += step.tail()
                            stepping = false
                        })
                    }
                    val links = RulebookWords.links(readBack)
                    Text("This is the rule I will add:", style = MaterialTheme.typography.labelLarge)
                    Surface(color = MaterialTheme.colorScheme.surfaceVariant, shape = RoundedCornerShape(Radius.panel), modifier = Modifier.fillMaxWidth().testTag("clarify-readback")) {
                        if (links.size > 1) Column(Modifier.padding(Space.l)) { ChainSpine(links, tag = "clarify-chain") }
                        else Text(readBack, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(Space.l))
                    }
                    if (RuleDraft.canAddStep(rule)) AddStepButton(tag = "clarify-add-step") { stepping = true }
                    if (links.size > 1) Hint(RulebookWords.STARTS_OVER)
                    Hint(NO_SAVE)
                    addFailure?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = WarnAmber, modifier = Modifier.testTag("clarify-add-failed")) }
                    BottomPrimary(if (adding) "Adding…" else "Add this rule", enabled = !adding, tag = "clarify-add") {
                        adding = true
                        addFailure = null
                        scope.launch {
                            try {
                                onAdd(rule)
                                onDismiss()
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                addFailure = e.message?.takeIf { it.isNotBlank() } ?: "The rule could not be added just now."
                            } finally { adding = false }
                        }
                    }
                    TextButton(onClick = { startAgain() }, modifier = Modifier.testTag("clarify-again")) { Text("Start again") }
                }
                is ClarifyStep.Refuse -> {
                    Text(s.message, style = MaterialTheme.typography.bodyLarge, color = WarnAmber, modifier = Modifier.testTag("clarify-refused"))
                    ActionButton("Start again", Modifier.fillMaxWidth(), tag = "clarify-again") { startAgain() }
                    ActionButton("Add it with the form", Modifier.fillMaxWidth(), tag = "clarify-form") { onForm() }
                }
            }
        }
    }
}

@Composable
private fun Choice(label: String, tag: String, selected: Boolean = false, onClick: () -> Unit) {
    FilterChip(selected = selected, onClick = onClick, label = { Text(label) }, modifier = Modifier.fillMaxWidth().testTag(tag))
}
