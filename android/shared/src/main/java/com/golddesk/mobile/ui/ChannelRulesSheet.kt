package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.ChannelRules
import com.golddesk.mobile.data.CopyStopSetting
import com.golddesk.mobile.data.CopyStopStatus
import com.golddesk.mobile.data.CopyStopWords
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.HoursGrid
import com.golddesk.mobile.data.SignalChannel
import com.golddesk.mobile.data.TakeProfitStep
import com.golddesk.mobile.data.TrailingLock
import com.golddesk.mobile.BuildConfig
import kotlinx.coroutines.launch

/**
 * One channel's trading rules: how its trades are taken off at the targets,
 * and how they are entered and layered. What is saved now is shown above the
 * controls in plain words, so a change can be read before it is made.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChannelRulesSheet(
    session: CoreSession,
    channel: SignalChannel,
    trader: com.golddesk.mobile.data.TelegramTrader? = null,
    onUseBrandSetup: (() -> Unit)? = null,
    onChanged: () -> Unit = {},
    onDismiss: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var saved by remember(channel.id) { mutableStateOf<ChannelRules?>(null) }
    var draft by remember(channel.id) { mutableStateOf<ChannelRules?>(null) }
    var saving by remember(channel.id) { mutableStateOf(false) }
    var copy by remember(channel.id) { mutableStateOf<CopyStopStatus?>(null) }
    var copyDraft by remember(channel.id) { mutableStateOf<CopyStopSetting?>(null) }
    var editingTraderRules by remember(channel.id) { mutableStateOf(false) }
    var currentSourceRules by remember(channel.id, channel.sourceRules) {
        mutableStateOf(
            channel.sourceRules.entries.singleOrNull()?.let { (tag, obj) ->
                tag to com.golddesk.mobile.data.SourceRules.read(obj)
            },
        )
    }
    LaunchedEffect(channel.id) {
        runCatching { session.client.channelRules(channel.id) }
            .onSuccess { saved = it; draft = it }
            .onFailure(onError)
        // An engine without the copy stop simply leaves the section out.
        runCatching { session.client.copyStops().firstOrNull { it.channelId == channel.id } }
            .onSuccess { copy = it; copyDraft = it?.copyStop }
    }
    val activeTag = currentSourceRules?.first ?: trader?.effectiveSource
    val activeSource = currentSourceRules?.second
    val activeSourceSummary = remember(activeSource) {
        activeSource?.takeUnless { it.isEmpty }?.let { com.golddesk.mobile.data.SourceRuleWords.summary(it) }
    }
    val syntheticTrader = remember(channel.id, channel.name, trader, activeTag) {
        trader ?: com.golddesk.mobile.data.TelegramTrader(
            channelId = channel.id,
            channel = channel.name,
            name = channel.name,
            rulesSource = activeTag,
        )
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        ChannelRulesBody(
            channel.name, saved, draft, saving,
            onEdit = { draft = it },
            onUndo = { draft = saved; copyDraft = copy?.copyStop },
            onSave = { r ->
                saving = true
                scope.launch {
                    runCatching {
                        if (r != saved) { val s = session.client.saveChannelRules(r); saved = s; draft = s }
                        val c = copyDraft
                        if (c != null && c != copy?.copyStop) {
                            val now = session.client.setCopyStop(channel.id, c).firstOrNull { it.channelId == channel.id }
                            copy = now; copyDraft = now?.copyStop ?: c
                        }
                    }
                        .onSuccess { onInfo("Trading rules saved for ${channel.name}"); onChanged() }
                        .onFailure(onError)
                    saving = false
                }
            },
            copy = copy,
            copyDraft = copyDraft,
            onCopyEdit = { copyDraft = it },
            onCopyAgain = {
                saving = true
                scope.launch {
                    runCatching { session.client.resetCopyStop(channel.id).firstOrNull { it.channelId == channel.id } }
                        .onSuccess { copy = it; copyDraft = it?.copyStop; onInfo("Copying ${channel.name} again, on a fresh count") }
                        .onFailure(onError)
                    saving = false
                }
            },
            activeSourceSummary = activeSourceSummary,
            editingTraderRules = editingTraderRules,
            onToggleEditTraderRules = if (activeTag != null) ({ editingTraderRules = !editingTraderRules }) else null,
            traderRulesEditor = if (editingTraderRules && activeTag != null) {
                {
                    TraderRulesEditor(
                        t = syntheticTrader,
                        now = activeSource,
                        channelFollowsUpdates = channel.followManagement,
                        busy = saving,
                        onSave = { updated ->
                            saving = true
                            scope.launch {
                                runCatching { session.client.setChannelSourceRules(channel.id, activeTag, updated) }
                                    .onSuccess {
                                        currentSourceRules = activeTag to updated
                                        editingTraderRules = false
                                        onInfo("Saved backtested trader rules for ${channel.name}")
                                        onChanged()
                                    }
                                    .onFailure(onError)
                                saving = false
                            }
                        },
                        onCancel = { editingTraderRules = false },
                    )
                }
            } else null,
            onUseBrandSetup = onUseBrandSetup,
        )
    }
}

/** The rules editor on plain data: what is saved, what is being typed, and the three things you do with it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ChannelRulesBody(
    name: String,
    saved: ChannelRules?,
    draft: ChannelRules?,
    saving: Boolean,
    onEdit: (ChannelRules) -> Unit,
    onUndo: () -> Unit,
    onSave: (ChannelRules) -> Unit,
    /** "Stop copying at a loss": its saved state and count, null on an engine without it. */
    copy: CopyStopStatus? = null,
    copyDraft: CopyStopSetting? = null,
    onCopyEdit: (CopyStopSetting) -> Unit = {},
    onCopyAgain: () -> Unit = {},
    /** Active trader-specific `source_rules` summary when this channel runs a trader profile over channel defaults. */
    activeSourceSummary: String? = null,
    editingTraderRules: Boolean = false,
    onToggleEditTraderRules: (() -> Unit)? = null,
    traderRulesEditor: (@Composable () -> Unit)? = null,
    onUseBrandSetup: (() -> Unit)? = null,
) {
        // The rarer layering controls sit behind "More options"; hiding them never changes a value.
        var more by remember(name) { mutableStateOf(false) }
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text("Trading rules", style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onSurface)
            Text(name, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
            val now = saved
            val r = draft
            if (now == null || r == null) {
                Hint("Loading this channel's rules…")
                return@Column
            }
            fun edit(next: ChannelRules) = onEdit(next)
            if (activeSourceSummary != null || onToggleEditTraderRules != null) {
                WorkspaceCard {
                    Text("Active backtested trader rules (base)", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                    Text(
                        activeSourceSummary ?: "Using channel fallback rules below — tap Edit or Reset to apply the trader's backtested base.",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    if (traderRulesEditor != null) {
                        Gap(6)
                        traderRulesEditor()
                    } else {
                        Text(
                            "These trader rules run as the live trade-management base (entry, layers, BE, TP partials, active UK hours, daily cap, follow updates).",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            onToggleEditTraderRules?.let { toggle ->
                                OutlinedButton(onClick = toggle, enabled = !saving, modifier = Modifier.weight(1f).heightIn(min = MinTap)) {
                                    Text("Edit trader rules")
                                }
                            }
                            onUseBrandSetup?.let { reset ->
                                OutlinedButton(onClick = reset, enabled = !saving, modifier = Modifier.weight(1f).heightIn(min = MinTap)) {
                                    Text("Reset to base")
                                }
                            }
                        }
                    }
                }
            }
            WorkspaceCard {
                Text("Now", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(now.summary(), style = MaterialTheme.typography.bodyMedium)
                Text(now.entrySummary(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (r != now) {
                    Gap(6)
                    Text("After saving", style = MaterialTheme.typography.labelSmall, color = WarnAmber)
                    Text(r.summary(), style = MaterialTheme.typography.bodyMedium)
                    Text(r.entrySummary(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }

            SectionTitle("Targets")
            Hint("Each step closes a share of the starting position when that target prints. What is left runs on the stop.")
            r.takeProfitPlan.forEachIndexed { i, step ->
                fun set(s: TakeProfitStep) = edit(r.copy(takeProfitPlan = r.takeProfitPlan.toMutableList().also { it[i] = s }))
                // Each step is its own block: the numbers on one line, then
                // what happens to the stop as a three-way switch whose every
                // choice is visible -- the old chip row scrolled one off-screen.
                Surface(Modifier.fillMaxWidth().padding(top = 4.dp), shape = RoundedCornerShape(Radius.panel), color = MaterialTheme.colorScheme.surfaceVariant) {
                    Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("Step ${i + 1}: at TP${step.target}, close ${ChannelRules.fmt(step.closePct)}%", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                            TextButton(onClick = { edit(r.copy(takeProfitPlan = r.takeProfitPlan.filterIndexed { j, _ -> j != i })) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove step") }
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            RuleNumber("Target number (1 = TP1)", step.target.toDouble(), Modifier.weight(1f)) { set(step.copy(target = it.toInt())) }
                            RuleNumber("Close (% of start)", step.closePct, Modifier.weight(1f)) { set(step.copy(closePct = it)) }
                        }
                        Text("Then the stop", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                            val opts = listOf("keep" to "Stays", "breakeven" to "To entry", "previous_target" to "To last target")
                            opts.forEachIndexed { j, (k, label) ->
                                SegmentedButton(
                                    selected = step.stopAfter == k, onClick = { set(step.copy(stopAfter = k)) },
                                    shape = SegmentedButtonDefaults.itemShape(j, opts.size), modifier = Modifier.heightIn(min = MinTap),
                                ) { Text(label, maxLines = 1) }
                            }
                        }
                    }
                }
            }
            OutlinedButton(onClick = {
                val next = (r.takeProfitPlan.maxOfOrNull { it.target } ?: 0) + 1
                val left = (100.0 - r.planTotal).coerceAtLeast(0.0)
                edit(r.copy(takeProfitPlan = r.takeProfitPlan + TakeProfitStep(target = next, closePct = minOf(50.0, left))))
            }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Add a step") }
            if (r.takeProfitPlan.isNotEmpty()) {
                SwitchLine(
                    title = "Small account: close the whole trade at the first step",
                    sentence = if (r.closeAllWhenTooSmall) "A trade too small to split (0.01) closes in full at the first step."
                    else "Off: a trade too small to split keeps running and only its stop moves.",
                    checked = r.closeAllWhenTooSmall,
                    enabled = !saving,
                ) { on -> edit(r.copy(closeAllWhenTooSmall = on)) }
                Hint("${ChannelRules.fmt(r.planTotal)}% closes at the steps; ${ChannelRules.fmt((100.0 - r.planTotal).coerceAtLeast(0.0))}% runs. A share smaller than the broker's minimum lot moves to the next step.")
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("No broker target on what runs", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Switch(checked = r.exit.brokerTarget == 0, onCheckedChange = { off ->
                    edit(r.copy(exit = r.exit.copy(brokerTarget = if (off) 0 else maxOf(now.exit.brokerTarget, 2))))
                })
            }
            Hint(
                if (r.exit.brokerTarget == 0) "What runs leaves only on its stop."
                else "The broker holds the first posted target past the last step, when the channel posts one."
            )

            SectionTitle("Profit protection after breakeven")
            SwitchLine(
                title = "Ladder stop to previous target (TP2+)",
                sentence = if (r.exit.ladder) "When TP2 hits, stop moves to TP1; at TP3 it moves to TP2, locking profit instead of risking breakeven."
                else "Off: stop stays at breakeven after TP1 unless a step above or trail moves it.",
                checked = r.exit.ladder,
                enabled = !saving,
            ) { on -> edit(r.copy(exit = r.exit.copy(ladder = on))) }
            Text("Lock extra pips at TP1", style = MaterialTheme.typography.bodySmall)
            val lockPips = r.exit.lockAtFirstPips ?: 0.0
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                val lockOpts = listOf(0.0 to "Entry (BE)", 10.0 to "+10p", 20.0 to "+20p", 30.0 to "+30p")
                lockOpts.forEachIndexed { j, (pips, label) ->
                    SegmentedButton(
                        selected = kotlin.math.abs(lockPips - pips) < 0.5,
                        onClick = { edit(r.copy(exit = r.exit.copy(lockAtFirstPips = pips))) },
                        shape = SegmentedButtonDefaults.itemShape(j, lockOpts.size),
                        modifier = Modifier.heightIn(min = MinTap),
                    ) { Text(label, maxLines = 1) }
                }
            }
            if (now.trailingAllowed) {
                Text("After breakeven", style = MaterialTheme.typography.bodySmall)
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    val beOpts = listOf("hold" to "Hold", "trail" to "Trail", "bank_half_then_trail" to "Half + Trail")
                    beOpts.forEachIndexed { j, (k, label) ->
                        SegmentedButton(
                            selected = r.afterBreakeven == k,
                            onClick = { edit(r.copy(afterBreakeven = k)) },
                            shape = SegmentedButtonDefaults.itemShape(j, beOpts.size),
                            modifier = Modifier.heightIn(min = MinTap),
                        ) { Text(label, maxLines = 1) }
                    }
                }
                if (r.afterBreakeven != "hold") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        RuleNumber("Trail distance (pips)", r.trailPips, Modifier.weight(1f)) { edit(r.copy(trailPips = it)) }
                        RuleNumber("Or trail × risk (R, 0 = pips)", r.trailR, Modifier.weight(1f)) { edit(r.copy(trailR = it)) }
                    }
                    Hint("When × risk is above 0 it overrides fixed pips so wide stops get proportional breathing room.")
                } else {
                    Hint("Hold keeps the stop on breakeven / target ladder so runners aren't shaken out by noise. One trade can still override its trail from its manage panel.")
                }
            } else {
                Text(TrailingLock.message(BuildConfig.BRAND_NAME, name), style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
                Hint("Trailing is turned off for this channel by the brand, but target laddering and TP1 profit lock still work.")
            }

            // Risk per channel (owner, 23 Nov): how much this channel's trades may risk.
            SectionTitle("How much to risk")
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                SegmentedButton(r.sizedByRisk, { if (!r.sizedByRisk) edit(r.copy(lotsPer100 = 0.0)) }, SegmentedButtonDefaults.itemShape(0, 2), Modifier.heightIn(min = MinTap)) { Text("By risk") }
                SegmentedButton(!r.sizedByRisk, { if (r.sizedByRisk) edit(r.copy(lotsPer100 = 0.01)) }, SegmentedButtonDefaults.itemShape(1, 2), Modifier.heightIn(min = MinTap)) { Text("By lot size") }
            }
            if (r.sizedByRisk) {
                RuleNumber("Risk per trade idea, % of the account", r.riskPct) { edit(r.copy(riskPct = it)) }
                Hint("Every layer of one trade idea together loses about this much if the stop is hit.")
            } else {
                RuleNumber("Lots per 100 of balance", r.lotsPer100) { edit(r.copy(lotsPer100 = it)) }
                RuleNumber("Most to risk on one trade idea, %", r.lotRuleMaxRiskPct) { edit(r.copy(lotRuleMaxRiskPct = it)) }
                Hint("The size follows the balance, not the stop: a wider stop risks more, up to the limit above.")
            }

            SectionTitle("Hours")
            ChannelHoursEditor(r.ukHours) { edit(r.copy(ukHours = it)) }

            SectionTitle("Entry and layers")
            Text("One entry in a zone goes at", style = MaterialTheme.typography.bodySmall)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                val opts = listOf("near_edge" to "Near edge", "middle" to "Middle", "far_edge" to "Far edge")
                opts.forEachIndexed { j, (k, label) ->
                    SegmentedButton(
                        selected = r.zoneEntry == k, onClick = { edit(r.copy(zoneEntry = k)) },
                        shape = SegmentedButtonDefaults.itemShape(j, opts.size), modifier = Modifier.heightIn(min = MinTap),
                    ) { Text(label, maxLines = 1) }
                }
            }
            Hint("Near fills most often; far gets the best price but is missed most often.")
            RuleNumber("Layers across a zone (1 = one entry)", r.rangeLayers.toDouble()) { edit(r.copy(rangeLayers = it.toInt())) }
            if (more) {
                RuleNumber("Most layers in one trade", r.maxLayers.toDouble()) { edit(r.copy(maxLayers = it.toInt())) }
                Text("Layer spacing", style = MaterialTheme.typography.bodySmall)
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    SegmentedButton(r.layerGapPips <= 0, { edit(r.copy(layerGapPips = 0.0)) }, SegmentedButtonDefaults.itemShape(0, 2), Modifier.heightIn(min = MinTap)) { Text("The channel's") }
                    SegmentedButton(r.layerGapPips > 0, { if (r.layerGapPips <= 0) edit(r.copy(layerGapPips = 30.0)) }, SegmentedButtonDefaults.itemShape(1, 2), Modifier.heightIn(min = MinTap)) { Text("Ours") }
                }
                if (r.layerGapPips > 0) {
                    RuleNumber("Pips between layers", r.layerGapPips) { edit(r.copy(layerGapPips = it)) }
                    RuleNumber("Our ladder behind a single entry (layers, 0 = none)", r.ladderLayers.toDouble()) { edit(r.copy(ladderLayers = it.toInt())) }
                }
                RuleNumber("Smallest stop, in pips (0 = the channel's stop)", r.minStopPips) { edit(r.copy(minStopPips = it)) }
                Hint("Room to breathe: a stop closer than this is moved out to it, and the size is worked out from that stop.")
                RuleNumber("Take entries this many pips better", r.entryOffsetPips) { edit(r.copy(entryOffsetPips = it)) }
                WeightsField(r.layerWeights) { edit(r.copy(layerWeights = it)) }
                Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Relayer messages may add layers", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    Switch(checked = r.acceptRelayers, onCheckedChange = { edit(r.copy(acceptRelayers = it)) })
                }
                Hint(if (r.acceptRelayers) "A relayer adds its layers, up to the most above." else "A relayer's stop and targets still reach the trade; its layers are not placed.")
            } else {
                val hidden = moreOptionsChanged(r)
                if (hidden > 0) Hint("$hidden more option${if (hidden == 1) "" else "s"} changed from the usual setting.")
            }
            TextButton(onClick = { more = !more }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (more) "Fewer options" else "More options") }

            SectionTitle("Smart reversal protection")
            SwitchLine(
                title = "Protect this channel's trades on reversal",
                sentence = if (r.reversalGuard?.enabled == true) "Custom for this channel (${r.reversalGuard.timeframe} · +${plainNumber(r.reversalGuard.minProfitR)}R · ${reversalActionLabel(r.reversalGuard.action)})."
                else "Follows account default (toggle on to protect this channel's signals automatically).",
                checked = r.reversalGuard?.enabled == true,
                enabled = !saving,
            ) { on ->
                edit(
                    r.copy(
                        reversalGuard = if (on) {
                            (r.reversalGuard ?: com.golddesk.mobile.data.ReversalGuardRule(enabled = true)).copy(enabled = true)
                        } else {
                            null
                        },
                    ),
                )
            }
            if (r.reversalGuard?.enabled == true) {
                ReversalGuardFields(rule = r.reversalGuard, enabled = !saving) { next ->
                    edit(r.copy(reversalGuard = next))
                }
            }

            val c = copyDraft
            if (copy != null && c != null) CopyStopSection(copy, c, saving, onCopyEdit, onCopyAgain)

            val copyChanged = copy != null && c != null && c != copy.copyStop
            val changed = r != now || copyChanged
            val problem = r.problem() ?: c?.takeIf { copyChanged }?.problem()
            problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            Gap(4)
            Button(
                enabled = changed && problem == null && !saving,
                onClick = { onSave(r) },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) { Text(when { saving -> "Saving…"; changed -> "Save rules"; else -> "No changes to save" }) }
            if (changed) TextButton(onClick = onUndo, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Undo changes") }
        }
}

/**
 * How many of the rules behind "More options" differ from where a new channel
 * starts (most layers 6, the channel's spacing, no ladder, no offset, equal
 * sizes, relayers add layers), so the collapsed group can say so in one line.
 */
internal fun moreOptionsChanged(r: ChannelRules): Int = listOf(
    r.maxLayers != 6, r.layerGapPips > 0, r.ladderLayers > 0, r.entryOffsetPips > 0, r.layerWeights.isNotEmpty(), !r.acceptRelayers, r.minStopPips > 0,
).count { it }

/**
 * "Stop copying at a loss": a switch, the loss in money or per cent of the
 * balance, and whether its open trades close too. When it has tripped, what
 * the channel lost and since when, and **Copy again** (outlined: **Save
 * rules** stays the one filled button).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CopyStopSection(
    status: CopyStopStatus,
    c: CopyStopSetting,
    busy: Boolean,
    onEdit: (CopyStopSetting) -> Unit,
    onCopyAgain: () -> Unit,
) {
    SectionTitle("Stop copying at a loss")
    CopyStopWords.pausedLine(status)?.let { line ->
        Text(line, style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
        Hint("New signals from this channel are not taken. Copy again starts a fresh count from now.")
        OutlinedButton(onClick = onCopyAgain, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Copy again") }
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Stop copying at a loss", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Switch(checked = c.enabled, onCheckedChange = { on ->
            onEdit(if (on && c.amount <= 0.0) c.copy(enabled = true, amount = if (c.isPct) 5.0 else 100.0) else c.copy(enabled = on))
        })
    }
    if (!c.enabled) {
        Hint("Off: this channel is copied whatever it loses.")
        return
    }
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        val opts = listOf(CopyStopSetting.MONEY to "Money", CopyStopSetting.PCT to "% of balance")
        opts.forEachIndexed { j, (k, label) ->
            SegmentedButton(
                selected = c.unit == k, onClick = { onEdit(c.copy(unit = k)) },
                shape = SegmentedButtonDefaults.itemShape(j, opts.size), modifier = Modifier.heightIn(min = MinTap),
            ) { Text(label, maxLines = 1) }
        }
    }
    val unitLabel = if (c.isPct) "% of balance" else status.currency.ifBlank { "account currency" }
    RuleNumber("Loss that stops copying ($unitLabel)", c.amount) { onEdit(c.copy(amount = it)) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Also close its trades", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Switch(checked = c.closeTrades, onCheckedChange = { onEdit(c.copy(closeTrades = it)) })
    }
    Hint(CopyStopWords.summary(c, status.currency) + ". Closed and open trades both count, from when you save it.")
    if (c == status.copyStop) CopyStopWords.progress(status)?.let { Hint(it) }
}

/**
 * The hours a channel may open trades, painted on the same UK-time week grid
 * as a strategy. All seven days show: a signal can arrive at the weekend.
 * Every block on saves as no grid at all, so the channel trades every hour.
 */
@Composable
internal fun ChannelHoursEditor(ukHours: List<Int>?, onChange: (List<Int>?) -> Unit) {
    val mask = HoursGrid.channelMask(ukHours)
    var refused by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(HoursGrid.channelLine(ukHours), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f).testTag("channel-hours-line"))
        WhyLink("Tap or drag to paint the hours this channel's new signals are taken, in UK time, summer time included. " +
            "A signal outside them is not traded. Trades already open are still managed. London opens at 08:00 and New York at 14:30, UK time.", "Hours")
    }
    HoursGridView(mask, rows = 7) { day, block, on ->
        val next = HoursGrid.setMask(mask, day, block, on)
        refused = next == null
        next?.let { onChange(HoursGrid.channelSaved(it)) }
    }
    if (refused) Text("▲ At least one block stays on.", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
    if (ukHours != null) TextButton(onClick = { refused = false; onChange(null) }, modifier = Modifier.testTag("channel-hours-every")) { Text("Every hour") }
}

/** Lot size of each layer relative to the first, typed as "1, 2, 2". */
@Composable
private fun WeightsField(weights: List<Double>, onChange: (List<Double>) -> Unit) {
    var text by remember { mutableStateOf(weights.joinToString(", ") { plain(it) }) }
    OutlinedTextField(
        value = text,
        onValueChange = { t ->
            text = t
            val parts = t.split(',', ' ').filter { it.isNotBlank() }
            val parsed = parts.mapNotNull { it.trim().toDoubleOrNull() }
            if (parsed.size == parts.size) onChange(parsed)
        },
        label = { Text("Layer sizes, first to last (1, 2, 2; blank = equal)") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Text),
        modifier = Modifier.fillMaxWidth(),
    )
}

@Composable
private fun RuleNumber(label: String, value: Double, modifier: Modifier = Modifier.fillMaxWidth(), onChange: (Double) -> Unit) {
    var text by remember(label) { mutableStateOf(plain(value)) }
    LaunchedEffect(value) { if (text.toDoubleOrNull() != value) text = plain(value) }
    OutlinedTextField(
        value = text,
        onValueChange = { t -> text = t; t.toDoubleOrNull()?.let(onChange) },
        label = { Text(label, maxLines = 1) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        modifier = modifier,
    )
}

private fun plain(v: Double): String = if (v == Math.floor(v) && Math.abs(v) < 1e9) v.toLong().toString() else v.toString()
