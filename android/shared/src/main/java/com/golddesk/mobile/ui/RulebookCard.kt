package com.golddesk.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.ChainProgress
import com.golddesk.mobile.data.RuleDraft
import com.golddesk.mobile.data.RuleLine
import com.golddesk.mobile.data.RulebookReading
import com.golddesk.mobile.data.RulebookView
import com.golddesk.mobile.data.RulebookWords
import com.golddesk.mobile.engine.AssistantPrompts
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * The rulebook: every rule in force with its age, any change waiting its 24
 * hours, today's loss against the daily limit, and one way to add rules:
 * written or spoken in your own words, or built step by step.
 */
@Composable
internal fun RulebookCard(
    view: RulebookView,
    guard: LossGuard.Guard?,
    showLossMeter: Boolean,
    nowMs: Long,
    busy: Boolean,
    onRemove: (String) -> Unit,
    onKeep: (String) -> Unit,
    onRead: suspend (String) -> RulebookReading,
    /** Adds these rules in order; calls the second argument once the sheet can close. */
    onAdd: (List<JsonObject>, () -> Unit) -> Unit,
    /** Sends a rule from the form: a new one when the id is null, else a change to that rule. Throws the engine's refusal. */
    onSaveRule: suspend (String?, JsonObject) -> Unit,
    /** The on-device assistant for sentences the reader left unread; null when there is none. */
    assistant: AssistantHook? = null,
    /** The follow-up questions for a sentence left unread (gd-core clarify.rs): the sentence and the answers so far, the step JSON back. */
    onClarify: (suspend (String, JsonObject) -> String)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    var adding by remember { mutableStateOf(false) }
    // The assistant's "make a rule ...": the sheet opens with those words in it; reading and adding are still the owner's taps.
    var seed by remember { mutableStateOf("") }
    val spokenRule = AssistantBus.rule
    LaunchedEffect(spokenRule) { spokenRule?.let { seed = it; adding = true; AssistantBus.rule = null } }
    var editingLine by remember { mutableStateOf<RuleLine?>(null) }
    var removing by remember { mutableStateOf<RuleLine?>(null) }
    WorkspaceCard {
        Text("Non-negotiables", style = MaterialTheme.typography.titleMedium, modifier = Modifier.testTag("non-negotiables"))
        Hint("Rules you set for yourself, checked on every trade. A new rule starts at once and is free to change for 24 hours. After that, any change takes 24 hours.")
        if (view.rules.isEmpty()) Text("None set yet.", style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
        for (line in view.rules) {
            val change = view.pending.firstOrNull { it.id == line.id }
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                val links = line.linkLines
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(if (links.size > 1) "✓ A rule with ${links.size} steps" else "✓ ${line.text}", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    if (RuleDraft.from(line.rule) != null) TextButton(onClick = { editingLine = line }, enabled = !busy, modifier = Modifier.testTag("rule-edit-${line.id}")) { Text("Edit") }
                    TextButton(onClick = { removing = line }, enabled = !busy, modifier = Modifier.testTag("rule-remove-${line.id}")) { Text("Remove") }
                }
                if (links.size > 1) {
                    val p = line.progress ?: ChainProgress()
                    ChainSpine(links, fired = p.fired, tag = "rule-chain-${line.id}")
                    Text(RulebookWords.progress(p, links.size), style = MaterialTheme.typography.bodySmall,
                        color = if (p.fired > 0) WarnAmber else scheme.onSurfaceVariant, modifier = Modifier.testTag("rule-progress-${line.id}"))
                    Text(RulebookWords.STARTS_OVER, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
                }
                Text(RulebookWords.age(line.freeUntilMs, nowMs), style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
                if (change != null) {
                    Text(RulebookWords.waiting(change, nowMs), style = MaterialTheme.typography.bodySmall, color = WarnAmber)
                    ActionButton("Keep it as it is", Modifier.fillMaxWidth(), enabled = !busy, tag = "rule-keep-${line.id}") { onKeep(change.id) }
                }
            }
        }
        if (showLossMeter) {
            val f = guard?.usedPct ?: 0f
            Box(Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(8.dp)).background(scheme.surfaceVariant)) {
                Box(Modifier.fillMaxWidth(f).fillMaxHeight().clip(RoundedCornerShape(8.dp))
                    .background(if (f >= 1f) LossRed else if (f >= 0.7f) WarnAmber else ProfitGreen))
            }
            guard?.let { Text("${plainMoney(it.used)} of ${plainMoney(it.limit)} lost today", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant) }
        }
        // One way in: write or say the rules, or build one step by step from inside the same sheet.
        ActionButton("Add rules", Modifier.fillMaxWidth(), enabled = !busy, tag = "nn-edit") { adding = true }
    }
    editingLine?.let { line ->
        RuleFormSheet(initial = RuleDraft.from(line.rule), onDismiss = { editingLine = null }, onSubmit = { onSaveRule(line.id, it) })
    }
    removing?.let { line ->
        AlertDialog(
            onDismissRequest = { removing = null },
            text = { Text(RulebookWords.removeAsk(line, nowMs)) },
            confirmButton = { TextButton(onClick = { removing = null; onRemove(line.id) }, modifier = Modifier.testTag("rule-remove-yes")) { Text("Remove") } },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("Keep it") } },
        )
    }
    if (adding) RulebookSheet(busy, onRead, assistant, onSaveRule, initial = seed, onClarify = onClarify, onDismiss = { adding = false; seed = "" }, onAdd = { rules -> onAdd(rules) { adding = false; seed = "" } })
}

private const val MAX_RULE_WORDS = 2_000

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun RulebookSheet(
    busy: Boolean,
    onRead: suspend (String) -> RulebookReading,
    assistant: AssistantHook?,
    onSaveRule: suspend (String?, JsonObject) -> Unit,
    initial: String = "",
    onClarify: (suspend (String, JsonObject) -> String)? = null,
    onDismiss: () -> Unit,
    onAdd: (List<JsonObject>) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var words by remember { mutableStateOf(initial) }
    var reading by remember { mutableStateOf<RulebookReading?>(null) }
    var reading_busy by remember { mutableStateOf(false) }
    var readFailed by remember { mutableStateOf(false) }
    val ticked = remember { mutableStateListOf<Boolean>() }
    var proposals by remember { mutableStateOf<List<AssistantPrompts.Proposal>>(emptyList()) }
    var assisting by remember { mutableStateOf(false) }
    val proposalTicked = remember { mutableStateListOf<Boolean>() }
    // Sentences the assistant could not read either: each one can be added with the form.
    var missed by remember { mutableStateOf<List<String>>(emptyList()) }
    var formFor by remember { mutableStateOf<String?>(null) }
    // "Help me set this one up": the engine's follow-up questions for one unread sentence. Only the tap on its read-back adds a rule.
    var helping by remember { mutableStateOf<String?>(null) }
    // "Build it step by step": the rule form, from inside this sheet.
    var building by remember { mutableStateOf(false) }
    if (building) RuleFormSheet(initial = null, onDismiss = { building = false }, onSubmit = { onSaveRule(null, it) })
    // "Add a step" under a rule read from the words: the step goes on the end of that rule before it is added.
    var steppingRead by remember { mutableStateOf<Int?>(null) }
    steppingRead?.let { i ->
        val r = reading?.rules?.getOrNull(i)
        val above = r?.let { RuleDraft.lastAction(it.rule) }
        if (r != null && above != null) StepSheet(above = above, lowestDayDown = RuleDraft.lowestDayDown(r.rule), onDismiss = { steppingRead = null }, onAdd = { step ->
            reading = reading?.let { got ->
                got.copy(rules = got.rules.mapIndexed { j, x -> if (j == i) x.copy(rule = RuleDraft.withStep(x.rule, step), text = x.text + step.tail()) else x })
            }
            steppingRead = null
        })
    }
    // Speaking into the box: on this phone only (Dictation.kt). What is said is added after what is typed, and is read
    // only when "Read my rules" is tapped, exactly as typed words are. While the mic is in use its panel (sound waves,
    // the words so far) takes the place of the box; the box comes back with what was heard added.
    var heardOver by remember { mutableStateOf("") }
    fun heard(said: String) { words = DictationText.join(heardOver, said, MAX_RULE_WORDS); reading = null; readFailed = false; proposals = emptyList(); missed = emptyList() }
    val mic = rememberOnDeviceMic(onFinal = ::heard)
    helping?.let { sentence ->
        onClarify?.let { clarify ->
            ClarifySheet(
                sentence = sentence,
                onClarify = clarify,
                onForm = { helping = null; formFor = sentence },
                onAdd = { rule ->
                    onSaveRule(null, rule)
                    reading = reading?.let { r -> r.copy(unread = r.unread - sentence) }
                    missed = missed - sentence
                },
                onDismiss = { helping = null },
            )
        }
    }
    formFor?.let { sentence ->
        // Nothing but the sentence goes in, as the rule's note.
        RuleFormSheet(
            initial = RuleDraft(base = buildJsonObject { put("note", sentence) }),
            onDismiss = { formFor = null },
            onSubmit = { onSaveRule(null, it); missed = missed - sentence; formFor = null },
        )
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        var selectedPackId by remember { mutableStateOf<String?>(null) }
        val selectedPack = com.golddesk.mobile.data.RulePresets.ALL.firstOrNull { it.id == selectedPackId }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text("Add non-negotiable rules", style = MaterialTheme.typography.headlineSmall)
            SectionTitle("Quick packs & chains (1-tap)")
            Hint("Tap any ready-made rule or escalation chain below to preview its plain-English steps and add in one tap.")
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                for (pack in com.golddesk.mobile.data.RulePresets.ALL) {
                    FilterChip(
                        selected = selectedPackId == pack.id,
                        onClick = { selectedPackId = if (selectedPackId == pack.id) null else pack.id },
                        label = { Text(pack.title) },
                        modifier = Modifier.testTag("pack-chip-${pack.id}"),
                    )
                }
            }
            if (selectedPack != null) {
                WorkspaceCard {
                    Text(selectedPack.title, style = MaterialTheme.typography.titleSmall)
                    Text(selectedPack.subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    val steps = selectedPack.previewSteps()
                    if (steps.size > 1) ChainSpine(steps, tag = "pack-chain-${selectedPack.id}")
                    else Text("• ${steps.first()}", style = MaterialTheme.typography.bodySmall)
                    ActionButton("Add ${selectedPack.title}", Modifier.fillMaxWidth(), enabled = !busy, tag = "pack-add-${selectedPack.id}") {
                        onAdd(selectedPack.toJsonList())
                    }
                }
            }
            SectionTitle("In your own words")
            if (mic.panel.covers) ListeningPanel(mic, tag = "nn")
            else {
                OutlinedTextField(
                    value = words, onValueChange = { words = it.take(MAX_RULE_WORDS); reading = null; readFailed = false; proposals = emptyList(); missed = emptyList() },
                    placeholder = { Text("Wait 15 minutes after session open. No trading 30 min around red folder news. Pause 60 min after 2 losses in a row, then 1 more loss stops the day.") },
                    minLines = 3, modifier = Modifier.fillMaxWidth().testTag("nn-words"),
                    trailingIcon = if (mic.available) ({
                        IconButton(
                            onClick = { heardOver = words; mic.toggle() },
                            enabled = !busy && !reading_busy && !mic.working,
                            modifier = Modifier.testTag("nn-mic").semantics { contentDescription = "Speak your rules" },
                        ) { Icon(Icons.Filled.Mic, null, tint = if (mic.working) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary) }
                    }) else null,
                )
                mic.downloadLine?.let { Hint(it) }
            }
            ActionButton("Read my rules", Modifier.fillMaxWidth(), enabled = words.isNotBlank() && !busy && !reading_busy && !mic.panel.covers, tag = "nn-read") {
                reading_busy = true
                scope.launch {
                    try {
                        val got = onRead(words)
                        ticked.clear(); repeat(got.rules.size) { ticked.add(true) }
                        reading = got; readFailed = false; proposals = emptyList(); proposalTicked.clear(); missed = emptyList()
                        // Only sentences the keyword reader left unread go to the on-device model.
                        if (got.unread.isNotEmpty() && assistant?.ready() == true) {
                            reading_busy = false
                            assisting = true
                            try {
                                proposals = assistant.propose(got.unread)
                                repeat(proposals.size) { proposalTicked.add(false) }
                                missed = got.unread.filter { s -> proposals.none { it.sentence == s } }
                                if (missed.size == 1 && proposals.isEmpty()) formFor = missed[0]
                            } catch (e: CancellationException) { throw e } catch (_: Exception) { proposals = emptyList() }
                            finally { assisting = false }
                        }
                    } catch (e: CancellationException) { throw e } catch (_: Exception) { readFailed = true }
                    finally { reading_busy = false }
                }
            }
            TextButton(onClick = { building = true }, enabled = !busy, modifier = Modifier.fillMaxWidth().testTag("rule-add")) { Text("Build it step by step") }
            if (readFailed) Hint("The rules could not be read just now. Try again.")
            reading?.let { got ->
                if (got.rules.isNotEmpty()) {
                    Text("Read as:", style = MaterialTheme.typography.labelLarge)
                    got.rules.forEachIndexed { i, r ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Checkbox(checked = ticked.getOrElse(i) { false }, enabled = !busy,
                                onCheckedChange = { if (i < ticked.size) ticked[i] = it }, modifier = Modifier.testTag("nn-rule-$i"))
                            Column(Modifier.weight(1f)) {
                                val links = RulebookWords.links(r.text)
                                if (links.size > 1) ChainSpine(links, tag = "nn-chain-$i") else Text(r.text, style = MaterialTheme.typography.bodyMedium)
                                Text(r.sentence, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        if (RuleDraft.canAddStep(r.rule)) AddStepButton(tag = "nn-add-step-$i") { steppingRead = i }
                    }
                }
                if (got.unread.isNotEmpty()) {
                    Text("Not read as a rule:", style = MaterialTheme.typography.labelLarge, color = WarnAmber)
                    for ((i, s) in got.unread.withIndex()) {
                        Text("• $s", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (onClarify != null) ActionButton("Help me set this one up", Modifier.fillMaxWidth(), enabled = !busy, tag = "nn-help-$i") { helping = s }
                    }
                    Hint("The app can only keep rules it can check: limits on risk, losses, trades, session open wait, time, news, stops and holding.")
                }
                if (assisting) Hint("The on-device assistant is reading what is left. This stays on your phone.", Modifier.testTag("nn-assisting"))
                for ((i, s) in missed.withIndex()) {
                    Text(AssistantPrompts.COULD_NOT_READ, style = MaterialTheme.typography.labelLarge, color = WarnAmber)
                    Text(s, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    ActionButton("Add it with the form", Modifier.fillMaxWidth(), enabled = !busy, tag = "nn-missed-$i") { formFor = s }
                }
                if (proposals.isNotEmpty()) {
                    Text(AssistantPrompts.LABEL, style = MaterialTheme.typography.labelLarge, color = WarnAmber, modifier = Modifier.testTag("nn-proposals"))
                    proposals.forEachIndexed { i, p ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Checkbox(checked = proposalTicked.getOrElse(i) { false }, enabled = !busy,
                                onCheckedChange = { if (i < proposalTicked.size) proposalTicked[i] = it }, modifier = Modifier.testTag("nn-proposal-$i"))
                            Column(Modifier.weight(1f)) {
                                Text(p.summary, style = MaterialTheme.typography.bodyMedium)
                                Text(p.sentence, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                if (p.text == null) Text("The app words this rule back to you once it accepts it.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                    val pickedProposals = proposals.filterIndexed { i, _ -> proposalTicked.getOrElse(i) { false } }
                    BottomPrimary(if (pickedProposals.size == 1) "Add 1 suggested rule" else "Add ${pickedProposals.size} suggested rules",
                        enabled = pickedProposals.isNotEmpty() && !busy, tag = "nn-save-proposals") {
                        onAdd(pickedProposals.map { it.rule })
                    }
                }
                val picked = got.rules.filterIndexed { i, _ -> ticked.getOrElse(i) { false } }
                if (got.rules.isNotEmpty()) {
                    BottomPrimary(if (picked.size == 1) "Add 1 rule" else "Add ${picked.size} rules", enabled = picked.isNotEmpty() && !busy, tag = "nn-save") {
                        onAdd(picked.map { it.rule })
                    }
                }
            }
            Hint("Educational & testing discipline tools only — not financial advice. Software rules can lag or fail; nothing beats manual judgment.")
        }
    }
}
