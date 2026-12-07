package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.ChannelFollow
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.FollowPlan
import com.golddesk.mobile.data.SignalChannel
import com.golddesk.mobile.data.SourceRuleWords
import com.golddesk.mobile.data.SourceRules
import com.golddesk.mobile.data.SourceRulesForm
import com.golddesk.mobile.data.TelegramTrader
import com.golddesk.mobile.data.TraderFollow
import com.golddesk.mobile.data.TraderWords
import com.golddesk.mobile.data.forScreen
import kotlinx.coroutines.launch

/** A follow waiting on the owner: a second look at a Skip, or Ask me / Auto for a channel that is Off (or not yet added). */
private sealed interface FollowAsk {
    data class ConfirmSkip(val trader: TelegramTrader) : FollowAsk
    data class ChooseMode(val trader: TelegramTrader, val sources: List<String>?, val ensureChannel: Boolean = false) : FollowAsk
}

/**
 * Telegram traders: every trader the desk has backtested, channel by channel
 * and, where several post in one channel, trader by trader. Each row has its
 * verdict and numbers; the sheet behind it has the settings tested and the
 * Follow switch.
 *
 * Following writes the same settings the Signals screen does, on the same
 * engine: a single-trader channel's mode (Off / Ask me / Auto), and for a
 * channel where several post, which of them it follows (`sources`) and
 * each one's own rules over the channel's (`source_rules`). Not the provider
 * profiles of the Traders screen.
 */
@Composable
internal fun TelegramTradersPanel(
    session: CoreSession,
    channels: List<SignalChannel>,
    armed: Boolean = true,
    onRules: (SignalChannel) -> Unit,
    onChanged: () -> Unit = {},
    onOpenTelegram: () -> Unit = {},
    onOpenEngine: () -> Unit = {},
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var traders by remember { mutableStateOf<List<TelegramTrader>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var follows by remember(session) { mutableStateOf<Map<Long, ChannelFollow>>(emptyMap()) }
    var brandSetups by remember(session) { mutableStateOf<Map<Long, kotlinx.serialization.json.JsonObject>>(emptyMap()) }
    // Each hub channel's pinned rules by id, from the same channel list: shown on the trader's card only.
    var pinnedById by remember(session) { mutableStateOf<Map<Long, com.golddesk.mobile.hub.HubPinned?>>(emptyMap()) }
    var showArchived by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<TelegramTrader?>(null) }
    var ask by remember { mutableStateOf<FollowAsk?>(null) }
    var busy by remember { mutableStateOf(false) }
    // A FORUM trader is listed on the group by tag; on this phone each has a topic row of its own, and that row is
    // the one Follow switches (a topic read "not on this phone" though it was there).
    val listed = remember(traders, follows, channels) {
        traders?.map { t ->
            val mapped = TraderFollow.onTopic(t, follows)
            if (mapped.channelId == t.channelId) t else mapped.copy(channel = channels.firstOrNull { it.id == mapped.channelId }?.name ?: t.channel)
        }
    }

    suspend fun loadFollows() {
        runCatching { session.client.channelFollows() }.onSuccess { follows = it }.onFailure(onError)
    }

    suspend fun load() {
        problem = null
        val hub = com.golddesk.mobile.hub.HubRuntime.session(context)
        if (hub == null) { problem = "Sign in to ${com.golddesk.mobile.BuildConfig.BRAND_NAME} to see the Telegram traders it has tested."; return }
        // Sync entitled hub channels onto the phone engine first so Turn on works right away.
        runCatching { hub.syncChannels(session.client) }
        val hubChannels = runCatching { hub.client.channels() }.getOrNull()
        brandSetups = hubChannels?.mapNotNull { c -> c.setup?.let { c.id to it } }?.toMap() ?: brandSetups
        // Every listed channel, null where nothing is pinned, so a topic with none never borrows its group's.
        pinnedById = hubChannels?.associate { c -> c.id to c.pinned } ?: pinnedById
        runCatching { hub.client.telegramTraders().traders }
            .onSuccess { traders = it }
            .onFailure { problem = "Could not load the Telegram traders: ${it.message ?: "no answer"}. Try again in a moment." }
        loadFollows()
    }
    LaunchedEffect(session) { load() }

    fun write(what: suspend () -> Unit, done: String) {
        if (busy) return
        busy = true
        scope.launch {
            runCatching { what() }.onSuccess { onInfo(done); onChanged() }.onFailure(onError)
            loadFollows()
            busy = false
        }
    }

    fun apply(t: TelegramTrader, follow: Boolean) {
        val state = follows[t.channelId] ?: ChannelFollow.ABSENT
        val known = listed.orEmpty().filter { it.channelId == t.channelId }.mapNotNull { it.source }
        when (val plan = TraderFollow.plan(state, t.source, follow, known)) {
            FollowPlan.Unchanged -> {}
            // Channel isn't on this phone's engine yet: let the user add & activate it in one step!
            FollowPlan.NotOnEngine -> if (follow) {
                ask = FollowAsk.ChooseMode(t, t.source?.let { listOf(it) }, ensureChannel = true)
            }
            is FollowPlan.ChooseMode -> ask = FollowAsk.ChooseMode(t, plan.sources, ensureChannel = false)
            is FollowPlan.Sources -> write(
                { session.client.setChannelSources(t.channelId, plan.sources) },
                if (follow) "Following ${t.name}" else "No longer following ${t.name}",
            )
            FollowPlan.TurnOff -> write(
                { session.client.setChannelMode(t.channelId, "off") },
                if (t.source == null) "${t.channel}: Off" else "${t.channel}: Off. No trader on it is followed now.",
            )
        }
    }

    fun toggle(t: TelegramTrader, follow: Boolean) {
        if (follow && t.verdict == "skip") ask = FollowAsk.ConfirmSkip(t) else apply(t, follow)
    }

    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle("Telegram traders")
        Hint("Every Telegram trader the desk has tested on the broker's ticks, with what the test says. Following one trades their calls by the channel's own trading rules.")
        Hint("Educational & testing software only — not financial advice. Settings shown are best-fit historical examples, not guarantees. Nothing beats manual trading; signal automation and backtests can fail or contain bugs, and you remain solely responsible for every trade.")
        problem?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium)
            OutlinedButton(onClick = { scope.launch { load() } }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
        }
        // Show every tested trader; channels not yet added to this phone can be added & turned on in one tap.
        val all = listed
        if (all == null && problem == null) Hint("Loading the Telegram traders…")
        if (all != null) {
            val archived = all.count { it.archived }
            if (archived > 0) SwitchLine("Show archived", "$archived traders from channels you no longer use.", showArchived) { showArchived = it }
            val rows = all.forScreen(showArchived)
            if (rows.isEmpty()) Hint("A trader shows here once the desk has tested a channel you receive.")
            for (t in rows) TraderRow(t, follows[t.channelId] ?: ChannelFollow.ABSENT, busy, PinnedRules.forChannel(t.channelId, pinnedById), onFollow = { toggle(t, true) }) { open = t }
        }
    }

    open?.let { t ->
        val state = follows[t.channelId] ?: ChannelFollow.ABSENT
        val siblings = listed.orEmpty().filter { it.channelId == t.channelId && it.source != null }
        val channel = channels.firstOrNull { it.id == t.channelId }
        TraderSheet(
            t, state, siblings, busy,
            armed = armed,
            channelFollowsUpdates = channel?.followManagement ?: true,
            onFollow = { toggle(t, it) },
            onRules = channel?.let { c -> { open = null; onRules(c) } },
            onOpenTelegram = { open = null; onOpenTelegram() },
            onOpenEngine = { open = null; onOpenEngine() },
            onSaveRules = { r ->
                t.effectiveSource?.let { source ->
                    write(
                        { session.client.setChannelSourceRules(t.channelId, source, r) },
                        if (r == null || r.isEmpty) "${t.name} uses the channel's trading rules" else "Saved ${t.name}'s rules",
                    )
                }
            },
            onDismiss = { open = null },
        )
    }

    when (val a = ask) {
        is FollowAsk.ConfirmSkip -> ConfirmSheet(
            title = "Follow a trader the test says to skip?",
            body = TraderWords.skipWarning(a.trader) + " ${TraderWords.verdictMeaning("skip")}",
            confirm = "Follow anyway",
            onConfirm = { ask = null; apply(a.trader, true) },
            onDismiss = { ask = null },
        )
        is FollowAsk.ChooseMode -> ModeSheet(a.trader, willAdd = a.ensureChannel) { mode ->
            ask = null
            if (mode != null) write(
                {
                    // Add the channel in Off mode first when not yet registered on this engine,
                    // then write sources before turning Ask me / Auto on.
                    if (a.ensureChannel) {
                        session.client.ensureChannel(
                            id = a.trader.channelId,
                            name = a.trader.channel.ifBlank { a.trader.name },
                            mode = "off",
                            setup = brandSetups[a.trader.channelId],
                        )
                    }
                    a.sources?.let { session.client.setChannelSources(a.trader.channelId, it) }
                    session.client.setChannelMode(a.trader.channelId, mode)
                },
                "Following ${a.trader.name} on ${modeLabel(mode)}",
            )
        }
        null -> {}
    }
}

/** Follow / Watch / Skip: a glyph, the word and its colour, never colour alone. */
@Composable
private fun VerdictChip(verdict: String) {
    val (glyph, colour) = when (verdict) {
        "follow" -> "✓" to ProfitGreen
        "watch" -> "▲" to WarnAmber
        else -> "✕" to LossRed
    }
    Surface(shape = RoundedCornerShape(Radius.chip), color = Color.Transparent, border = BorderStroke(1.dp, colour)) {
        Text("$glyph ${TraderWords.verdict(verdict)}", style = MaterialTheme.typography.labelMedium, color = colour, maxLines = 1,
            modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
    }
}

@Composable
private fun rColour(v: Double): Color = when {
    kotlin.math.abs(v) < 0.05 -> MaterialTheme.colorScheme.onSurface
    v > 0 -> ProfitGreen
    else -> LossRed
}

/** Where the trader stands on this engine, in one short phrase. */
private fun followLine(t: TelegramTrader, state: ChannelFollow): String = when {
    !state.present -> "Not added yet · tap Turn on"
    state.follows(t.source) -> "Followed on ${modeLabel(state.mode)}"
    else -> "Off: not traded"
}

@Composable
private fun TraderRow(t: TelegramTrader, state: ChannelFollow, busy: Boolean, pinned: com.golddesk.mobile.hub.HubPinned?, onFollow: () -> Unit, onOpen: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        Modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("telegram-trader-${t.key}"),
        shape = RoundedCornerShape(Radius.card), color = scheme.surface,
        border = BorderStroke(1.dp, if (state.follows(t.source)) scheme.primary else scheme.outline.copy(alpha = 0.6f)),
    ) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(t.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                VerdictChip(t.verdict)
            }
            Text(
                (if (t.source != null) "${t.channel} · " else "") + followLine(t, state) + if (t.archived) " · archived" else "",
                style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(TraderWords.r(t.displaySumR), style = MaterialTheme.typography.titleSmall, color = rColour(t.displaySumR))
                Text("· profit factor ${TraderWords.profitFactor(t.displayProfitFactor)} · ${TraderWords.winPct(t.displayWinPct)}",
                    style = MaterialTheme.typography.bodyMedium, color = scheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Hint("Halves ${TraderWords.halves(t.displayFirstHalfR, t.displaySecondHalfR)} · ${TraderWords.trades(t.displayFilled)} · ${TraderWords.period(t.from, t.to)}")
            // The channel's pinned rules, when the hub read any: shown only, never traded on.
            PinnedRuleLine(pinned)
            // Turn on is always available — if the channel isn't on the engine yet, tapping adds it first.
            if (!state.follows(t.source)) {
                androidx.compose.material3.Button(onClick = onFollow, enabled = !busy, modifier = Modifier.heightIn(min = MinTap).testTag("telegram-trader-follow-${t.key}")) {
                    Text(if (state.present) "Turn on" else "Add & turn on")
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TraderSheet(
    t: TelegramTrader,
    state: ChannelFollow,
    siblings: List<TelegramTrader>,
    busy: Boolean,
    armed: Boolean,
    channelFollowsUpdates: Boolean,
    onFollow: (Boolean) -> Unit,
    onRules: (() -> Unit)?,
    onOpenTelegram: () -> Unit,
    onOpenEngine: () -> Unit,
    onSaveRules: (SourceRules?) -> Unit,
    onDismiss: () -> Unit,
) {
    // Every trader with a tag (including FORUM topics mapped via TraderFollow.onTopic) keeps its own rules on this phone.
    val rulesTag = t.effectiveSource
    val hasOwn = rulesTag != null && state.present
    val own = if (hasOwn) state.rulesFor(rulesTag) else null
    val ownWords = if (own == null || own.isEmpty) null else " and this trader's own rules"
    var editing by remember(t.key) { mutableStateOf(false) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text(t.name, style = MaterialTheme.typography.headlineSmall)
            Hint(t.channel + if (t.archived) " · archived" else "")
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                VerdictChip(t.verdict)
                Text(
                    TraderWords.verdictMeaning(t.verdict) +
                        if (t.profile != null) " (Based on the live trader profile backtest below.)" else " (Based on the out-of-sample best setting below.)",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                )
            }

            // The switch is always usable: if the channel isn't added to this phone yet,
            // toggling it on automatically registers the channel and opens Ask me / Auto.
            val following = state.follows(t.source)
            val sentence = when {
                !state.present -> TraderWords.notOnPhone(t.channel)
                following -> "Followed on ${modeLabel(state.mode)}: its calls are traded by ${t.channel}'s trading rules${ownWords.orEmpty()}."
                state.on -> "${t.channel} is on ${modeLabel(state.mode)}, but not for this trader."
                else -> "${t.channel} is Off. Turn it on, then pick Ask me (you confirm each trade) or Auto."
            }
            SwitchLine(if (following) "✓ On" else "Turn on", sentence, following, enabled = !busy, onChange = onFollow)
            if (!state.present) {
                TextButton(onClick = onOpenTelegram, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                    Text("Or connect your own Telegram account →")
                }
            }
            if (following && !armed) {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(Radius.control),
                    color = WarnAmber.copy(alpha = 0.12f),
                    border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.45f)),
                ) {
                    Row(
                        Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text("▲ Account is disarmed — Auto trades wait until you arm.", style = MaterialTheme.typography.bodySmall, color = WarnAmber, modifier = Modifier.weight(1f))
                        TextButton(onClick = onOpenEngine) { Text("Arm") }
                    }
                }
            }
            if (t.source != null && state.present && !state.everyone) {
                val names = state.sources.map { s -> siblings.firstOrNull { it.source.equals(s, ignoreCase = true) }?.name?.substringAfter(" · ") ?: s }
                Hint("${t.channel} follows only: ${names.joinToString(", ")}. A trader who starts posting there later is not followed until you turn them on.")
            }
            onRules?.let { SettingsLink("Trading rules", "How ${t.channel}'s trades are entered, layered and taken off", it) }

            if (hasOwn) {
                SectionTitle("This trader's rules")
                if (editing) {
                    TraderRulesEditor(
                        t, own, channelFollowsUpdates, busy,
                        onSave = { editing = false; onSaveRules(it) },
                        onCancel = { editing = false },
                    )
                } else {
                    Text(SourceRuleWords.summary(own), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.testTag("trader-rules-summary"))
                    Hint("Over ${t.channel}'s trading rules, for this trader's calls only. Anything not set here follows the channel.")
                    OutlinedButton(onClick = { editing = true }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("trader-rules-edit")) { Text("Edit rules") }
                }
            }

            SectionTitle(if (t.profile != null) "Live profile backtest" else "The test")
            KeyValue("Total", TraderWords.r(t.displaySumR), rColour(t.displaySumR))
            KeyValue("Profit factor", TraderWords.profitFactor(t.displayProfitFactor))
            KeyValue("Won", String.format(java.util.Locale.UK, "%.0f%%", t.displayWinPct))
            KeyValue("Average per trade", TraderWords.r(t.displayAvgR))
            KeyValue("Worst drawdown", if (t.displayMaxDrawdownR > 0) "−" + TraderWords.r(t.displayMaxDrawdownR).removePrefix("+") else "0.0R")
            KeyValue("First half", TraderWords.r(t.displayFirstHalfR), rColour(t.displayFirstHalfR))
            KeyValue("Second half", TraderWords.r(t.displaySecondHalfR), rColour(t.displaySecondHalfR))
            KeyValue("Trades", "${t.displayFilled} filled of ${t.signals} calls")
            KeyValue("Period", TraderWords.period(t.from, t.to))

            SectionTitle("Settings tested")
            Text("Baseline", style = MaterialTheme.typography.titleSmall)
            Hint(
                TraderWords.setting(t.baseline) +
                    if (t.profile != null) ". Baseline result: ${TraderWords.r(t.sumR)} (${TraderWords.trades(t.filled)}, PF ${TraderWords.profitFactor(t.profitFactor)})."
                    else ". The numbers above are this setting's.",
            )
            Text("Best on the first half", style = MaterialTheme.typography.titleSmall)
            val best = t.best
            if (best == null) Hint("Too few trades to choose a better setting.")
            else {
                Hint(TraderWords.setting(best) + ".")
                Hint(listOfNotNull(
                    best.sumR?.let { "${TraderWords.r(it)} in all" },
                    best.trades?.let { TraderWords.trades(it) },
                    best.profitFactor?.let { "profit factor ${TraderWords.profitFactor(it)}" },
                ).joinToString(" · "))
                Hint(TraderWords.bestResult(best).replaceFirstChar { it.uppercase() } + ". The verdict is this setting's.")
            }
            Hint(
                if (ownWords != null) "Following uses the channel's trading rules and this trader's own rules above, not these settings."
                else "Following uses the channel's own trading rules, not these settings."
            )

            Gap(4)
            Text(TraderWords.note(t), style = MaterialTheme.typography.bodySmall, color = WarnAmber)
            TextButton(onClick = onDismiss, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Close") }
        }
    }
}

/**
 * One trader's own rules, edited in place in the trader's sheet. Each control
 * starts on what is saved; "The channel's" leaves that rule to the channel.
 * What the form does not show (a partial past TP1, the trail distance, how
 * long a limit waits) is kept as it was ([SourceRulesForm.toRules]).
 */
@Composable
internal fun TraderRulesEditor(
    t: TelegramTrader,
    now: SourceRules?,
    channelFollowsUpdates: Boolean,
    busy: Boolean,
    onSave: (SourceRules?) -> Unit,
    onCancel: () -> Unit,
) {
    var f by remember(now) { mutableStateOf(SourceRulesForm.from(now)) }
    val base = now ?: SourceRules()
    val next = f.toRules(now)
    val changed = next != base
    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Hint("Now: ${SourceRuleWords.summary(now)}.")
        if (changed) Hint("After saving: ${SourceRuleWords.summary(next)}.")

        Text("Entry", style = MaterialTheme.typography.titleSmall)
        Choices(listOf(null, "edge", "middle", "far", "split"), f.entry, SourceRuleWords::entryChoice) { f = f.copy(entry = it) }
        Hint(f.entry?.let { SourceRuleWords.entry(it) + "." } ?: "Entered where ${t.channel}'s trading rules say.")

        Text("Layers", style = MaterialTheme.typography.titleSmall)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RulesNumber("Layers (0 = the channel's)", f.layerCount.toDouble(), Modifier.weight(1f)) { f = f.copy(layerCount = it.toInt()) }
            if (f.layerCount > 1) RulesNumber("Pips apart (0 = the channel's)", f.layerSpacingPips, Modifier.weight(1f)) { f = f.copy(layerSpacingPips = it) }
        }
        SwitchLine(
            "Layer only when told",
            "One entry per call; a second only when he says to layer.",
            f.layerOnlyWhenTold ?: false,
        ) { f = f.copy(layerOnlyWhenTold = it) }

        Text("Stop", style = MaterialTheme.typography.titleSmall)
        RulesNumber("Largest stop in pips (0 = the channel's)", f.maxStopPips) { f = f.copy(maxStopPips = it) }
        SwitchLine("Breakeven at TP1", "Moves the stop to entry once TP1 prints.", f.breakevenAtTp1 ?: false) { f = f.copy(breakevenAtTp1 = it) }
        RulesNumber("Or once this many pips ahead (0 = not)", f.breakevenAtPips) { f = f.copy(breakevenAtPips = it) }

        Text("Taking it off", style = MaterialTheme.typography.titleSmall)
        RulesNumber("Close at TP1 (% of the trade, 0 = none)", f.tp1ClosePct) { f = f.copy(tp1ClosePct = it) }
        val later = base.exit?.partials.orEmpty().filter { it.target != 1 && it.closePct > 0 }
        if (later.isNotEmpty()) Hint("Also kept: " + later.joinToString(", ") { "${plainNumber(it.closePct)}% at TP${it.target}" } + ".")
        Text("What is left", style = MaterialTheme.typography.bodySmall)
        Choices(listOf(null, "last_target", "ladder", "trail"), f.runner, SourceRuleWords::runnerChoice) { f = f.copy(runner = it) }
        Hint(SourceRuleWords.runnerMeaning(f.runner))

        Text("His updates", style = MaterialTheme.typography.titleSmall)
        SwitchLine(
            "Follow his updates",
            "Moves the stop, takes breakeven or closes when he says so." + if (f.followUpdates == null) " Now as ${t.channel} is set." else "",
            f.followUpdates ?: channelFollowsUpdates,
        ) { f = f.copy(followUpdates = it) }

        Text("Stepping away", style = MaterialTheme.typography.titleSmall)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RulesNumber("Losses in a row (0 = never)", f.coolOffLosses.toDouble(), Modifier.weight(1f)) { f = f.copy(coolOffLosses = it.toInt()) }
            if (f.coolOffLosses > 0) RulesNumber("Hours away", f.coolOffHours, Modifier.weight(1f)) { f = f.copy(coolOffHours = it) }
        }
        Hint(
            if (f.coolOffLosses > 0) "Takes none of his calls for ${plainNumber(f.coolOffHours)} h after ${f.coolOffLosses} losses in a row. A loss counts once it closes."
            else "Never steps away from his calls."
        )

        Text("Session, daily cap & partials", style = MaterialTheme.typography.titleSmall)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            RulesNumber("UK start hour (-1 = off)", f.sessionStartHour.toDouble(), Modifier.weight(1f)) { f = f.copy(sessionStartHour = it.toInt()) }
            RulesNumber("UK end hour (-1 = off)", f.sessionEndHour.toDouble(), Modifier.weight(1f)) { f = f.copy(sessionEndHour = it.toInt()) }
        }
        Hint(
            if (f.sessionStartHour >= 0 && f.sessionEndHour >= 0) SourceRuleWords.session(com.golddesk.mobile.data.SourceActiveHours(f.sessionStartHour, f.sessionEndHour)) + " (calls outside are skipped; open trades still managed)."
            else "No active-hours filter."
        )
        RulesNumber("Max trades/day (0 = no cap)", f.maxTradesPerDay.toDouble()) { f = f.copy(maxTradesPerDay = it.toInt()) }
        SwitchLine(
            "Close worst entries first",
            "On partial closes of layered positions, closes the worst-priced entries first.",
            f.closeWorstFirst ?: false,
        ) { f = f.copy(closeWorstFirst = it) }

        val problem = f.problem(now)
        problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        Gap(4)
        Button(
            enabled = changed && problem == null && !busy,
            onClick = { onSave(next.takeUnless { it.isEmpty }) },
            shape = RoundedCornerShape(Radius.control),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("trader-rules-save"),
        ) { Text(when { busy -> "Saving…"; changed -> "Save rules"; else -> "No changes to save" }) }
        if (!base.isEmpty) {
            OutlinedButton(onClick = { onSave(null) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Use the channel's rules") }
        }
        TextButton(onClick = onCancel, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Cancel") }
    }
}

/** One choice of a few, the chosen chip ticked as well as filled; null is "The channel's". */
@Composable
private fun Choices(options: List<String?>, chosen: String?, label: (String?) -> String, onChoose: (String?) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        for (o in options) {
            val on = o == chosen
            FilterChip(
                selected = on,
                onClick = { onChoose(o) },
                label = { Text((if (on) "✓ " else "") + label(o), maxLines = 1) },
                modifier = Modifier.heightIn(min = MinTap),
            )
        }
    }
}

@Composable
private fun RulesNumber(label: String, value: Double, modifier: Modifier = Modifier.fillMaxWidth(), onChange: (Double) -> Unit) {
    var text by remember(label) { mutableStateOf(plainNumber(value)) }
    LaunchedEffect(value) { if (text.toDoubleOrNull() != value) text = plainNumber(value) }
    OutlinedTextField(
        value = text,
        onValueChange = { v -> text = v; v.toDoubleOrNull()?.let(onChange) },
        label = { Text(label, maxLines = 1) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        modifier = modifier,
    )
}

/** A second look before following a trader the test says to skip. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ConfirmSheet(title: String, body: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(title, style = MaterialTheme.typography.headlineSmall)
            Text("▲ $body", style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
            OutlinedButton(onClick = onConfirm, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("follow-skip-confirm")) { Text(confirm) }
            Button(onClick = onDismiss, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Keep it as it is") }
        }
    }
}

/** The channel is Off (or not yet added): Ask me or Auto, the same two words as its mode switch. Null is "Keep it as it is". */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ModeSheet(t: TelegramTrader, willAdd: Boolean = false, onChoose: (String?) -> Unit) {
    ModalBottomSheet(onDismissRequest = { onChoose(null) }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text("Follow ${t.name}", style = MaterialTheme.typography.headlineSmall)
            Text(
                (if (willAdd) "This adds ${t.channel} to your phone. " else "${t.channel} is Off. ") +
                    (if (t.source != null) "It will follow this trader only. " else "") +
                    "Ask me asks before each trade. Auto places it and tells you after.",
                style = MaterialTheme.typography.bodyMedium,
            )
            Button(onClick = { onChoose("notify") }, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("follow-ask-me")) { Text(modeLabel("notify")) }
            OutlinedButton(onClick = { onChoose("auto") }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("follow-auto")) { Text(modeLabel("auto")) }
            TextButton(onClick = { onChoose(null) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Keep it as it is") }
        }
    }
}
