package com.golddesk.mobile.ui

import androidx.compose.material.icons.automirrored.filled.ArrowBack
import kotlin.math.roundToInt
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import kotlinx.coroutines.delay
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.height
import kotlinx.coroutines.CancellationException
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.foundation.layout.size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.ChannelStandings
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.SignalChannel
import com.golddesk.mobile.data.SignalsState
import com.golddesk.mobile.data.SignalRecord
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.coroutines.launch
import java.util.Locale

/**
 * Signals: what is waiting for an answer, what is on, and which channels are
 * allowed to trade.
 *
 * The message as the provider wrote it is shown above our reading of it. That
 * is the whole point of the screen — approving a trade means agreeing with an
 * interpretation, and you cannot agree with one you cannot see.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SignalsScreen(
    session: CoreSession,
    contentPadding: PaddingValues,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    /** The brand's hub, when signed in: its signals join the inbox under their own title. */
    hub: com.golddesk.mobile.hub.HubSession? = null,
    /** Current auth state for the brand's hub, so signed-out users get a 1-tap sign-in path instead of Personal Telegram. */
    hubAuthState: com.golddesk.mobile.hub.HubAuthState? = null,
    /** Opens the brand sign-in / account screen. */
    onOpenHubSignIn: () -> Unit = {},
    /** Opens the Engine / Arm page when the user taps "Arm now" from the readiness banner. */
    onOpenEngine: () -> Unit = {},
) {
    val hubSignals = hub?.signals?.collectAsState()?.value.orEmpty()
    val hubStatus = hub?.streamStatus?.collectAsState()?.value
    // Each channel's pinned rules from the hub, for the cards; fetched once here as well as on every channel sync.
    val hubPinned = hub?.pinned?.collectAsState()?.value.orEmpty()
    LaunchedEffect(hub) { hub?.refreshPinned() }
    var tab by remember(session) { mutableStateOf("Inbox") }
    // Inside Channels: switch cleanly between all channels and backtested Telegram traders.
    var channelsSubTab by remember(session) { mutableStateOf("Channels") }
    // Opened from a signal's result notification: its decision trail is in History.
    val linked by AppLinks.signal.collectAsState()
    LaunchedEffect(linked) { if (linked != null) { tab = "History"; AppLinks.signal.value = null } }
    OnPageStart(Screen.Signals::class) { part ->
        tab = if (part == "Traders") "Channels" else part
        channelsSubTab = if (part == "Traders") "Traders" else "Channels"
    }
    var state by remember(session) { mutableStateOf(SignalsState()) }
    var history by remember(session) { mutableStateOf<List<SignalRecord>>(emptyList()) }
    var telegramStatus by remember(session) { mutableStateOf<com.golddesk.mobile.data.TelegramStatus?>(null) }
    var historyFilter by remember(session) { mutableStateOf("All") }
    // Which channel's signals the feed shows: one choice for the inbox and history.
    var sourceFilter by remember(session) { mutableStateOf("All") }
    // Recent M1 candles, fetched only while the audit is open, so a filtered
    // zone signal can say whether price ever reached the zone and by how much
    // it missed — the "did we actually miss it" proof.
    var xauM1 by remember(session) { mutableStateOf<List<CoreBar>>(emptyList()) }
    var btcM1 by remember(session) { mutableStateOf<List<CoreBar>>(emptyList()) }
    LaunchedEffect(session, tab) {
        if (tab != "History") return@LaunchedEffect
        while (true) {
            runCatching { session.client.bars("XAUUSD", "M1", 800) }.onSuccess { xauM1 = it }
            runCatching { session.client.bars("BTCUSD", "M1", 800) }.onSuccess { btcM1 = it }
            com.golddesk.mobile.engine.visibleDelay(30_000)
        }
    }
    var busy by remember(session) { mutableStateOf("") }
    var standings by remember(session) { mutableStateOf(ChannelStandings()) }
    var rulesFor by remember(session) { mutableStateOf<SignalChannel?>(null) }
    val context = androidx.compose.ui.platform.LocalContext.current
    val hubChanges by com.golddesk.mobile.hub.HubRuntime.changes.collectAsState()
    val configuredHub = remember(hubChanges) { com.golddesk.mobile.hub.HubRuntime.session(context) }
    val historyAuth = configuredHub?.auth?.state?.collectAsState()?.value as? com.golddesk.mobile.hub.HubAuthState.SignedIn
    val historyIdentity = configuredHub?.let { configured -> historyAuth?.let { com.golddesk.mobile.data.SignalSource("hub", configured.baseUrl, configured.tenant, it.userId) } }
    var historyEntitlements by remember(session) { mutableStateOf<Pair<com.golddesk.mobile.data.SignalSource, Set<Long>>?>(null) }
    // Each channel's record from the brand's hub, when signed in to one.
    var records by remember { mutableStateOf<Map<Long, com.golddesk.mobile.hub.HubChannelRecord>>(emptyMap()) }
    var brandSetups by remember { mutableStateOf<Map<Long, kotlinx.serialization.json.JsonObject>>(emptyMap()) }
    // Backtested trader stats matched onto each channel id, so All channels shows verdict + recent half trend inline.
    var tradersByChannel by remember { mutableStateOf<Map<Long, com.golddesk.mobile.data.TelegramTrader>>(emptyMap()) }
    // Updated backtested desk setups for channels the owner has customised.
    var setupOffers by remember(session) { mutableStateOf<Map<Long, com.golddesk.mobile.data.SetupStep.Offer>>(emptyMap()) }
    val scope = rememberCoroutineScope()

    suspend fun refresh() {
        val active = com.golddesk.mobile.hub.HubRuntime.active()
        val signedIn = active?.auth?.state?.value as? com.golddesk.mobile.hub.HubAuthState.SignedIn
        historyEntitlements = if (active != null && signedIn != null) {
            val source = com.golddesk.mobile.data.SignalSource("hub", active.baseUrl, active.tenant, signedIn.userId)
            runCatching { source to active.client.channels().map { it.id }.toSet() }.getOrNull()
        } else null
        runCatching { session.client.signals() }.onSuccess { state = it }.onFailure(onError)
        runCatching { session.client.signalHistory() }.onSuccess { history = it }.onFailure(onError)
        // Quietly: an engine that predates /standings is not an error worth a
        // banner, it just means nothing is held.
        runCatching { session.client.standings() }.onSuccess { standings = it }
        runCatching { session.client.telegramStatus() }.onSuccess { telegramStatus = it }
    }

    LaunchedEffect(session) {
        while (true) {
            refresh()
            com.golddesk.mobile.engine.visibleDelay(5_000)
        }
    }

    // Sync entitled Hub channels as soon as Signals opens (and again when switching to Channels),
    // so channels and backtested traders are immediately present and toggleable without hunting.
    LaunchedEffect(session, hub, tab) {
        if (tab != "Inbox" && tab != "Channels") return@LaunchedEffect
        val activeHub = hub ?: com.golddesk.mobile.hub.HubRuntime.session(context) ?: return@LaunchedEffect
        records = runCatching { activeHub.client.channelRecords(30) }.getOrNull()?.associateBy { it.channelId } ?: records
        brandSetups = runCatching { activeHub.client.channels() }.getOrNull()?.mapNotNull { c -> c.setup?.let { c.id to it } }?.toMap() ?: brandSetups
        runCatching { activeHub.syncChannels(session.client) }.onSuccess { setupOffers = it; refresh() }
        // Match backtested trader verdicts + recent half-split performance onto every topic channel.
        val follows = runCatching { session.client.channelFollows() }.getOrNull().orEmpty()
        val fetchedTraders = runCatching { activeHub.client.telegramTraders().traders }.getOrNull()
        if (fetchedTraders != null) {
            val mapped = fetchedTraders.map { com.golddesk.mobile.data.TraderFollow.onTopic(it, follows) }
            tradersByChannel = mapped.associateBy { it.channelId }
        }
    }

    fun decide(id: String, approve: Boolean) {
        if (busy.isNotEmpty()) return
        busy = id
        scope.launch {
            try {
                if (approve) onInfo(com.golddesk.mobile.engine.TradeWords.approved(session.client.approveSignal(id)).first)
                else { session.client.rejectSignal(id); onInfo("Signal declined") }
                refresh()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // Plain words, never the engine's text; a leg the broker has
                // not answered yet was sent, not refused.
                if (approve) {
                    val (title, body) = com.golddesk.mobile.engine.TradeWords.approveFailed(e)
                    if (title == com.golddesk.mobile.engine.TradeWords.SENT_TITLE) onInfo("$title. $body") else onError(IllegalStateException("$title. $body", e))
                    refresh()
                } else onError(e)
            } finally {
                busy = ""
            }
        }
    }

    // Every signal view is visible directly on one top strip — no hidden gear icon
    // swapping out the navigation behind the user's back.
    val armed = session.state?.engine?.armed == true
    val configuredAuto = state.channels.count { it.mode == "auto" }
    val heldAuto = standings.channels.count { it.held && it.configuredMode == "auto" }
    val activeAuto = (configuredAuto - heldAuto).coerceAtLeast(0)
    val askCount = state.channels.count { it.mode == "notify" } + heldAuto
    val telegramReady = telegramStatus?.let { it.running && it.authorization == "authorizationStateReady" } == true
    val effectiveHubAuth = hubAuthState ?: configuredHub?.auth?.state?.collectAsState()?.value
    val hubConfigured = configuredHub != null
    val hubSignedIn = hub != null || effectiveHubAuth is com.golddesk.mobile.hub.HubAuthState.SignedIn
    val hubEnded = effectiveHubAuth as? com.golddesk.mobile.hub.HubAuthState.Ended
    val hubReady = hub != null && hubStatus == com.golddesk.mobile.hub.StreamStatus.Live
    var syncingHub by remember(session) { mutableStateOf(false) }

    fun syncHubChannelsNow() {
        val activeHub = hub ?: configuredHub ?: return
        if (!hubSignedIn || syncingHub) return
        syncingHub = true
        scope.launch {
            try {
                val offers = activeHub.syncChannels(session.client)
                setupOffers = offers
                val list = runCatching { activeHub.client.channels() }.getOrNull().orEmpty()
                brandSetups = list.mapNotNull { c -> c.setup?.let { c.id to it } }.toMap()
                refresh()
                onInfo(
                    if (list.isEmpty()) "Synced — no cloud channels assigned to this account yet"
                    else "Synced ${list.size} ${com.golddesk.mobile.BuildConfig.BRAND_NAME} channel${if (list.size == 1) "" else "s"}",
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                onError(e)
            } finally {
                syncingHub = false
            }
        }
    }

    Column(Modifier.fillMaxSize().padding(contentPadding)) {
    val settingUp = tab == "Channels" || tab == "Telegram"
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Where signals come from is set up behind the gear; what they did is the page itself.
        val views = if (settingUp) listOf(
            "Channels" to (if (state.channels.isNotEmpty()) "Channels · ${state.channels.size}" else "Channels"),
            "Telegram" to (if (telegramReady) "Telegram · connected" else "Telegram"),
        ) else listOf(
            "Inbox" to (if (state.pending.isNotEmpty()) "Inbox · ${state.pending.size}" else "Inbox"),
            "History" to "History",
            "Performance" to "Performance",
        )
        if (settingUp) IconButton(onClick = { tab = "Inbox" }) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back to inbox")
        }
        for ((key, label) in views) FilterChip(
            selected = tab == key, onClick = { tab = key },
            label = { Text(label, maxLines = 1) },
            modifier = Modifier.heightIn(min = MinTap),
        )
        if (!settingUp) IconButton(onClick = { tab = "Channels" }) {
            Icon(Icons.Filled.Settings, contentDescription = "Channel settings")
        }
    }
    androidx.activity.compose.BackHandler(enabled = tab == "Channels" || tab == "Telegram") { tab = "Inbox" }
    val threads = remember(history, historyIdentity, historyEntitlements, hubChanges) {
        SignalFeed.threads(history.filter { com.golddesk.mobile.data.signalHistoryVisible(it.message,
            com.golddesk.mobile.hub.HubRuntime.hubUrl(context).isNotEmpty(), historyIdentity,
            historyEntitlements?.takeIf { it.first == historyIdentity }?.second) }
            .groupBy { it.message.channel to it.message.messageId }
            .values.map { revs -> revs.sortedBy { it.id } }        // oldest → newest
            .sortedByDescending { it.last().id })                   // newest signal first
    }
    val sources = SignalFeed.sourceChips(state.pending.map { it.channel } + hubSignals.map { it.channel } +
        state.baskets.map { it.channel } + threads.map { it.revs.last().message.channel })
    // A channel that has gone from the feed shows everything again rather than nothing.
    val activeSource = if (sourceFilter in sources) sourceFilter else "All"
    fun fromSource(channel: String) = activeSource == "All" || channel.trim() == activeSource
    if ((tab == "Inbox" || tab == "History") && sources.size > 2) Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        for (s in sources) FilterChip(
            selected = activeSource == s, onClick = { sourceFilter = s },
            label = { Text(s, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            modifier = Modifier.heightIn(min = MinTap),
        )
    }
    // Channels and Telegram are settings: searched as the rest are. What is found lies over the list, which stays as it was.
    val settingsPage = if (settingUp) SettingsIndex.page(tab) else null
    val search = rememberSettingsSearching(settingsPage).takeIf { settingUp }
    search?.let { SettingsSearchField(it, Modifier.padding(horizontal = 16.dp)) }
    val listState = androidx.compose.foundation.lazy.rememberLazyListState()
    androidx.compose.runtime.CompositionLocalProvider(LocalSettingsPage provides settingsPage) {
    // A row further down is not there until it is scrolled to.
    val wanted = wantedSetting()
    LaunchedEffect(wanted, state.channels.size) {
        if (wanted == null) return@LaunchedEffect
        delay(200)
        for (i in 0 until listState.layoutInfo.totalItemsCount) { if (SettingAsked.found || SettingAsked.want != wanted) break; listState.scrollToItem(i); delay(60) }
    }
    Box(Modifier.fillMaxWidth().weight(1f)) {
    LazyColumn(
        Modifier.fillMaxSize().then(if (search?.any == true) Modifier.clearAndSetSemantics {} else Modifier), state = listState,
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // Unified 3-step Signal Readiness checklist so you can see at a glance
        // whether signals are arriving, which channels are active, and whether the engine is armed.
        if (tab == "Inbox" || tab == "Channels") item(key = "signal-readiness") {
            SignalReadinessCard(
                hubConfigured = hubConfigured,
                hubSignedIn = hubSignedIn,
                hubEnded = hubEnded != null,
                hubReady = hubReady,
                telegramReady = telegramReady,
                totalChannels = state.channels.size,
                autoCount = activeAuto,
                askCount = askCount,
                armed = armed,
                onSourceAction = {
                    when {
                        hubConfigured && !hubSignedIn -> onOpenHubSignIn()
                        hubSignedIn && !hubReady -> syncHubChannelsNow()
                        else -> tab = "Telegram"
                    }
                },
                onOpenChannels = { tab = "Channels" },
                onArm = onOpenEngine,
            )
        }
        // When signed out of the brand hub, surface a direct 1-tap sign-in card so
        // granted cloud channels (e.g. Signal Forum) are restored instead of dumping
        // the user onto Personal Telegram.
        if ((tab == "Inbox" || tab == "Channels") && hubConfigured && !hubSignedIn) {
            item(key = "hub-sign-in-banner") {
                WorkspaceCard {
                    Text(
                        if (hubEnded != null) "Signed out of ${com.golddesk.mobile.BuildConfig.BRAND_NAME}"
                        else "Sign in to ${com.golddesk.mobile.BuildConfig.BRAND_NAME} for your channels",
                        style = MaterialTheme.typography.titleMedium,
                        color = if (hubEnded != null) WarnAmber else MaterialTheme.colorScheme.onSurface,
                    )
                    Hint(
                        if (hubEnded != null) {
                            "${hubEnded.reason} Sign back in to restore your granted signal channels and live feed."
                        } else {
                            "Sign in with your ${com.golddesk.mobile.BuildConfig.BRAND_NAME} account to sync the signal channels assigned to you automatically."
                        },
                    )
                    Gap(6)
                    Button(
                        onClick = onOpenHubSignIn,
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) {
                        Text("Sign in to ${com.golddesk.mobile.BuildConfig.BRAND_NAME}")
                    }
                }
            }
        }
        if (tab == "Inbox") item {
            // Suggestions waiting on an answer, and holds already in force.
            // Nothing is demoted until it is answered, so the card asks rather
            // than reports.
            val asking = standings.channels.filter {
                it.holdSuggested && !it.holdApproved && !it.holdDismissed && it.configuredMode == "auto"
            }
            val inForce = standings.channels.filter { it.held && it.configuredMode == "auto" }
            if (asking.isNotEmpty() || inForce.isNotEmpty()) {
                WorkspaceCard {
                    if (asking.isNotEmpty()) {
                        Text(
                            "${asking.size} channel${if (asking.size == 1) "" else "s"} losing money",
                            style = MaterialTheme.typography.titleSmall,
                            color = WarnAmber,
                        )
                        Text(
                            "Still on Auto. Ask me first and it asks you about each signal instead; it goes back to Auto by itself once it recovers.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        for (row in asking) {
                            Gap(6)
                            Text(row.name, style = MaterialTheme.typography.bodyMedium)
                            row.reason?.let {
                                Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Button(modifier = Modifier.weight(1f).heightIn(min = MinTap), onClick = {
                                    scope.launch {
                                        runCatching { session.client.decideHold(row.id, true) }
                                            .onSuccess { standings = it; onInfo("${row.name} will ask before placing") }
                                            .onFailure(onError)
                                    }
                                }) { Text("Ask me first", style = MaterialTheme.typography.labelSmall) }
                                OutlinedButton(modifier = Modifier.weight(1f).heightIn(min = MinTap), onClick = {
                                    scope.launch {
                                        runCatching { session.client.decideHold(row.id, false) }
                                            .onSuccess { standings = it; onInfo("${row.name} stays on Auto") }
                                            .onFailure(onError)
                                    }
                                }) { Text("Keep on Auto", style = MaterialTheme.typography.labelSmall) }
                            }
                        }
                    }
                    if (inForce.isNotEmpty()) {
                        if (asking.isNotEmpty()) Gap(8)
                        Text(
                            "${inForce.size} held off Auto at your request",
                            style = MaterialTheme.typography.titleSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        for (row in inForce) {
                            Gap(4)
                            Text(row.name, style = MaterialTheme.typography.bodyMedium)
                            OutlinedButton(modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
                                scope.launch {
                                    runCatching { session.client.decideHold(row.id, false) }
                                        .onSuccess { standings = it; onInfo("${row.name} back on Auto") }
                                        .onFailure(onError)
                                }
                            }) { Text("Put back on Auto", style = MaterialTheme.typography.labelSmall) }
                        }
                    }
                }
            }
        }
        if (tab == "Inbox") {
            val pending = state.pending.filter { fromSource(it.channel) }
            val baskets = state.baskets.filter { fromSource(it.channel) }
            item {
                SectionTitle("Waiting for you")
                if (pending.isEmpty()) {
                    Hint(if (state.pending.isEmpty()) "Nothing waiting. A signal from a channel set to Ask me waits here, and on your phone, until you answer it."
                        else "Nothing waiting from $activeSource. Choose All to see every channel.")
                }
            }
            items(pending, key = { it.id }) { p ->
                PendingSignalCard(p, busy = busy, quote = session.quotes[p.plan.symbol], digits = session.state?.specs?.get(p.plan.symbol)?.digits ?: 2,
                    onDecide = { approve -> decide(p.id, approve) })
            }
            // What the engine did with each hub signal it was given, from its
            // journal: the same message, matched by channel and message id.
            // Skip any signal already shown above in "Waiting for you" so the
            // same call never appears twice in the inbox.
            val pendingKeys = state.pending.map { it.channelId to it.messageId }.toSet()
            val hubCalls = threads.map { it.revs.last() }.filter { it.message.source?.kind == "hub" }
                .associateBy { it.message.channelId to it.message.messageId }
            if (hub != null && hubStatus != null) hubSignalItems(
                hubSignals.filter { fromSource(it.channel) && (it.channelId to it.messageId) !in pendingKeys },
                hubStatus,
                pinned = hubPinned,
            ) { s ->
                hubCalls[s.channelId to s.messageId]?.let { call ->
                    val p = state.pending.firstOrNull { it.channelId == call.message.channelId && it.messageId == call.message.messageId }
                    val b = SignalFeed.basketId(call)?.let { id -> state.baskets.firstOrNull { it.id == id } }
                    val symbol = p?.plan?.symbol ?: b?.symbol
                    val buy = (p?.plan?.side ?: b?.side) != "sell"
                    SignalFeed.status(call, p, SignalFeed.fill(b, session.state?.positions.orEmpty(), session.state?.orders.orEmpty()),
                        symbol?.let { session.quotes[it] }?.let { if (buy) it.ask else it.bid } ?: 0.0,
                        symbol?.let { session.state?.specs?.get(it)?.digits } ?: 2)
                }
            }

            item {
                SectionTitle("Open baskets")
                if (baskets.isEmpty()) Hint(if (state.baskets.isEmpty()) "Nothing open from signals. A signal with layers shows here as one trade, with one stop for all its entries."
                    else "Nothing open from $activeSource.")
            }
            items(baskets, key = { it.id }) { b ->
                Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                        DirectionTag(b.side != "sell", b.side)
                        Column(Modifier.weight(1f)) {
                            Text(
                                "${marketName(b.symbol)} · ${b.tickets.size} ${if (b.tickets.size == 1) "entry" else "entries"}",
                                style = MaterialTheme.typography.bodyLarge,
                            )
                            Hint(
                                "${b.channel} · stop ${String.format(Locale.UK, "%.2f", b.stop)}" +
                                    b.targets.take(3).mapIndexed { i, t -> " · TP${i + 1} " + String.format(Locale.UK, "%.2f", t) }.joinToString(""),
                            )
                        }
                        if (b.riskFree) {
                            Text("✓ at breakeven", style = MaterialTheme.typography.labelMedium, color = ProfitGreen)
                        }
                    }
                    val positions = session.state?.positions.orEmpty()
                    val orders = session.state?.orders.orEmpty()
                    val buy = b.side != "sell"
                    val fill = SignalFeed.fill(b, positions, orders)
                    SignalLevels(SignalFeed.basketLevels(b, positions, orders), now = session.quotes[b.symbol]?.let { if (buy) it.bid else it.ask } ?: 0.0,
                        entry = fill?.price ?: 0.0, buy = buy, digits = session.state?.specs?.get(b.symbol)?.digits ?: 2)
                }
            }

        }
        if (tab == "Performance") item { Column(Modifier.fillMaxWidth()) { PerformancePanel(session, onError) } }
        if (tab == "Telegram") item { Column(Modifier.fillMaxWidth()) { NativeTelegramPanel(session, onChannels = { tab = "Channels" }, onChannelAdded = { scope.launch { refresh() } }) } }
        if (tab == "History") {
            // One card per signal, not per revision: every edit of the same
            // post is folded into its own card so an edited signal can be
            // audited in one place — the whole change, oldest to newest, with
            // what the desk did at each step.
            // A follow-up from the channel ("move SL to BE", "TP1 hit") sits
            // on its call's card as a dated line, not as a card of its own.
            val bySource = threads.filter { fromSource(it.revs.last().message.channel) }
            val shown = if (historyFilter == "All") bySource else bySource.filter { signalCategory(it.revs.last()) == historyFilter }
            item {
                SectionTitle("Message history")
                Hint("What each channel posted, and what the desk did with it and why.")
                Gap(8)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(bottom = 4.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for ((f, label) in listOf("All" to "All", "Followed" to "Traded", "Filtered" to "Not traded", "Cancelled" to "Cancelled")) {
                        FilterChip(
                            selected = historyFilter == f,
                            onClick = { historyFilter = f },
                            label = { Text(label, maxLines = 1) },
                            colors = FilterChipDefaults.filterChipColors(),
                            modifier = Modifier.heightIn(min = MinTap),
                        )
                    }
                }
                if (shown.isEmpty()) Hint(if (historyFilter == "All" && activeSource == "All") "No messages yet. Each post from a channel you read shows here with what the desk did and why." else "No messages in this view. Choose All to see every message.")
            }
            val basketsById = state.baskets.associateBy { it.id }
            val nonEmptyShown = shown.filter { it.revs.isNotEmpty() }
            itemsIndexed(nonEmptyShown, key = { idx, it -> "g-${it.revs.last().message.channel}-${it.revs.last().message.messageId}-$idx" }) { _, thread ->
                val call = thread.revs.last()
                val pending = state.pending.firstOrNull { it.channelId == call.message.channelId && it.messageId == call.message.messageId }
                val basket = SignalFeed.basketId(call)?.let { basketsById[it] }
                val symbol = pending?.plan?.symbol ?: basket?.symbol
                SignalHistoryCard(thread.revs, xauM1, btcM1, updates = thread.updates, pending = pending, basket = basket,
                    positions = session.state?.positions.orEmpty(), orders = session.state?.orders.orEmpty(),
                    quote = symbol?.let { session.quotes[it] }, digits = symbol?.let { session.state?.specs?.get(it)?.digits } ?: 2)
            }
        }
        if (tab == "Channels") {
            val showTradersTab = state.channels.any { it.id in tradersByChannel }
            if (showTradersTab) {
                item(key = "channels-subtab") {
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        val subOpts = listOf("Channels" to "All channels", "Traders" to "Backtested traders")
                        subOpts.forEachIndexed { idx, (k, label) ->
                            SegmentedButton(
                                selected = channelsSubTab == k,
                                onClick = { channelsSubTab = k },
                                shape = SegmentedButtonDefaults.itemShape(idx, subOpts.size),
                                modifier = Modifier.heightIn(min = MinTap),
                            ) { Text(label, maxLines = 1) }
                        }
                    }
                }
            }
            if (showTradersTab && channelsSubTab == "Traders") {
                item(key = "telegram-traders-panel") {
                    Column(Modifier.fillMaxWidth()) {
                        TelegramTradersPanel(
                            session = session,
                            channels = state.channels,
                            armed = armed,
                            onRules = { rulesFor = it },
                            onChanged = { scope.launch { refresh() } },
                            onOpenTelegram = { tab = "Telegram" },
                            onOpenEngine = onOpenEngine,
                            onError = onError,
                            onInfo = onInfo,
                        )
                    }
                }
            } else {
                item {
                    SectionTitle("Channels")
                    Hint("Off logs messages without trading. Ask me confirms each call before placing. Auto trades automatically while armed.")
                    if (state.channels.isEmpty()) {
                        Gap(8)
                        if (hubConfigured && !hubSignedIn) {
                            Hint("Sign in to ${com.golddesk.mobile.BuildConfig.BRAND_NAME} above to load your granted channels, or link your own Telegram account for private groups.")
                            Gap(6)
                            OutlinedButton(onClick = { tab = "Telegram" }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                                Text("Link personal Telegram instead")
                            }
                        } else if (hubSignedIn) {
                            Hint("No channels synced yet. Tap below to refresh your ${com.golddesk.mobile.BuildConfig.BRAND_NAME} channels, or link your personal Telegram for private groups.")
                            Gap(6)
                            Button(
                                enabled = !syncingHub,
                                onClick = ::syncHubChannelsNow,
                                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                            ) {
                                Text(if (syncingHub) "Syncing channels…" else "Sync ${com.golddesk.mobile.BuildConfig.BRAND_NAME} channels")
                            }
                            Gap(6)
                            OutlinedButton(onClick = { tab = "Telegram" }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                                Text("Link personal Telegram")
                            }
                        } else {
                            Hint("No signal channels added yet. Connect your Telegram account in 1 tap to follow any channel or group you are in.")
                            Gap(6)
                            Button(onClick = { tab = "Telegram" }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                                Text("Connect Telegram (1 tap)")
                            }
                        }
                    }
                }
                items(state.channels, key = { it.id }) { c ->
                    var summary by remember(c.id, rulesFor, c.sourceRules) { mutableStateOf<String?>(null) }
                    LaunchedEffect(c.id, rulesFor, c.sourceRules) {
                        if (rulesFor == null) {
                            val own = c.sourceRules.values.singleOrNull()?.let { com.golddesk.mobile.data.SourceRules.read(it) }
                                ?.takeUnless { it.isEmpty }
                            summary = if (own != null) {
                                com.golddesk.mobile.data.SourceRuleWords.summary(own)
                            } else {
                                runCatching { session.client.channelRules(c.id) }.getOrNull()?.summary()
                            }
                        }
                    }
                    ChannelRow(
                        c,
                        armed = armed,
                        record = records[c.id],
                        trader = tradersByChannel[c.id],
                        held = standings.channels.firstOrNull { it.id == c.id && it.held && it.configuredMode == "auto" }?.reason,
                        rulesSummary = summary,
                        onRules = { rulesFor = c },
                        setupOffer = setupOffers[c.id],
                        onAcceptOffer = { offer ->
                            scope.launch {
                                val kept = com.golddesk.mobile.hub.HubRuntime.session(context)?.setupRecords
                                runCatching { if (kept != null) session.client.acceptSetup(c.id, offer, kept) else session.client.applySetup(c.id, offer.setup) }
                                    .onSuccess { setupOffers = setupOffers - c.id; onInfo("${c.name}: updated to backtested desk setup"); refresh() }
                                    .onFailure(onError)
                            }
                        },
                        onDismissOffer = { offer ->
                            com.golddesk.mobile.hub.HubRuntime.session(context)?.setupRecords?.dismiss(session.client.engineKey, c.id, offer.hash)
                            setupOffers = setupOffers - c.id
                        },
                        onUseBrandSetup = brandSetups[c.id]?.let { setup ->
                            {
                                scope.launch {
                                    runCatching { session.client.applySetup(c.id, setup) }
                                        .onSuccess { setupOffers = setupOffers - c.id; onInfo("${c.name}: now on ${com.golddesk.mobile.BuildConfig.BRAND_NAME}'s backtested base setup"); refresh() }
                                        .onFailure(onError)
                                }
                            }
                        },
                    ) { mode ->
                        scope.launch {
                            runCatching {
                                // When turning a channel ON that lacks its backtested trader rules, apply the desk's
                                // backtested base first so trade management (TP/BE/session/follow updates) is active immediately.
                                val baseSetup = brandSetups[c.id]
                                if (mode != "off" && c.mode == "off" && c.sourceRules.isEmpty() && baseSetup != null) {
                                    runCatching { session.client.applySetup(c.id, baseSetup) }
                                }
                                session.client.setChannelMode(c.id, mode)
                            }
                                .onSuccess { refresh() }
                                .onFailure(onError)
                        }
                    }
                }
            }
        }
    }
    search?.takeIf { it.any }?.let {
        Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) { SettingsSearchResults(it) }
    }
    }
    }
    }
    rulesFor?.let { c ->
        ChannelRulesSheet(
            session = session,
            channel = c,
            trader = tradersByChannel[c.id],
            onUseBrandSetup = brandSetups[c.id]?.let { setup ->
                {
                    scope.launch {
                        runCatching { session.client.applySetup(c.id, setup) }
                            .onSuccess { setupOffers = setupOffers - c.id; onInfo("${c.name}: reset to backtested base setup"); refresh() }
                            .onFailure(onError)
                    }
                }
            },
            onChanged = { scope.launch { refresh() } },
            onDismiss = { rulesFor = null },
            onError = onError,
            onInfo = onInfo,
        )
    }
}

/** A channel's three modes, engine value to the glossary word (docs/UX_GUIDE.md). */
internal val channelModes = listOf("off" to "Off", "notify" to "Ask me", "auto" to "Auto")

internal fun modeLabel(mode: String): String = channelModes.firstOrNull { it.first == mode }?.second ?: mode

/**
 * One-glance 3-step Signal Readiness summary: Source → Channels → Execution.
 * Every gate is visible and 1-tap fixable so the user never has to guess why a
 * signal did or didn't fire.
 */
@Composable
private fun SignalReadinessCard(
    hubConfigured: Boolean,
    hubSignedIn: Boolean,
    hubEnded: Boolean,
    hubReady: Boolean,
    telegramReady: Boolean,
    totalChannels: Int,
    autoCount: Int,
    askCount: Int,
    armed: Boolean,
    onSourceAction: () -> Unit,
    onOpenChannels: () -> Unit,
    onArm: () -> Unit,
) {
    val recentTimings by com.golddesk.mobile.data.Timing.signals.collectAsState()
    val lastSpeedMs = remember(recentTimings) {
        recentTimings.lastOrNull()?.let { t ->
            val sum = (t.toHubMs ?: 0L) + (t.toPhoneMs ?: 0L)
            if (sum > 0L) sum else null
        }
    }
    val brand = com.golddesk.mobile.BuildConfig.BRAND_NAME
    val sourceOk = hubReady || telegramReady
    val sourceText = when {
        hubReady && telegramReady -> "$brand feed + your Telegram live"
        hubReady -> "$brand signal feed live"
        telegramReady -> "Your Telegram live"
        hubConfigured && hubEnded -> "Signed out of $brand"
        hubConfigured && !hubSignedIn -> "Sign in to $brand for channels"
        hubSignedIn -> "Connecting to $brand feed…"
        else -> "Connect Telegram to receive signals"
    }
    val sourceCta = when {
        sourceOk -> null
        hubConfigured && !hubSignedIn -> "Sign in"
        hubSignedIn -> "Sync"
        else -> "Connect"
    }
    val channelsOk = autoCount > 0 || askCount > 0
    val channelsText = when {
        totalChannels == 0 -> "No channels added yet"
        !channelsOk -> "$totalChannels channel${if (totalChannels == 1) "" else "s"} — all Off"
        else -> buildList {
            if (autoCount > 0) add("$autoCount Auto")
            if (askCount > 0) add("$askCount Ask me")
        }.joinToString(" · ")
    }
    val execOk = armed
    val speedNote = lastSpeedMs?.let { " · ⚡ ${com.golddesk.mobile.data.Timing.words(it)}" } ?: " · ⚡ Fast-path"
    val execText = if (armed) "Armed · live execution on$speedNote" else "Disarmed · Auto won't trade yet"

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(Radius.card),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.35f)),
    ) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            ReadinessStepRow(
                step = "1",
                ok = sourceOk,
                label = "Source",
                status = sourceText,
                cta = sourceCta,
                onClick = onSourceAction,
            )
            HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.16f))
            ReadinessStepRow(
                step = "2",
                ok = channelsOk,
                label = "Channels",
                status = channelsText,
                cta = if (channelsOk) null else "Set up",
                onClick = onOpenChannels,
            )
            HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.16f))
            ReadinessStepRow(
                step = "3",
                ok = execOk,
                label = "Execution",
                status = execText,
                cta = if (execOk) null else "Arm",
                onClick = onArm,
            )
        }
    }
}

@Composable
private fun ReadinessStepRow(
    step: String,
    ok: Boolean,
    label: String,
    status: String,
    cta: String?,
    onClick: () -> Unit,
) {
    val accent = if (ok) ProfitGreen else WarnAmber
    val glyph = if (ok) "●" else "▲"
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            "$step.",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(glyph, style = MaterialTheme.typography.labelSmall, color = accent)
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurface,
        )
        Text(
            status,
            style = MaterialTheme.typography.bodySmall,
            color = if (ok) MaterialTheme.colorScheme.onSurfaceVariant else WarnAmber,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (cta != null) {
            Text(
                "$cta ›",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
                maxLines = 1,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ChannelRow(
    c: SignalChannel,
    armed: Boolean = true,
    record: com.golddesk.mobile.hub.HubChannelRecord? = null,
    trader: com.golddesk.mobile.data.TelegramTrader? = null,
    held: String? = null,
    rulesSummary: String? = null,
    onRules: () -> Unit,
    setupOffer: com.golddesk.mobile.data.SetupStep.Offer? = null,
    onAcceptOffer: (com.golddesk.mobile.data.SetupStep.Offer) -> Unit = {},
    onDismissOffer: (com.golddesk.mobile.data.SetupStep.Offer) -> Unit = {},
    onUseBrandSetup: (() -> Unit)? = null,
    onMode: (String) -> Unit,
) {
    val (badgeLabel, badgeColor) = when {
        c.mode == "auto" && held != null -> "▲ Auto · Held" to WarnAmber
        c.mode == "auto" && !armed -> "▲ Auto · Disarmed" to WarnAmber
        c.mode == "auto" -> "● Auto · Live" to ProfitGreen
        c.mode == "notify" -> "● Ask me" to MaterialTheme.colorScheme.primary
        else -> "○ Off" to MaterialTheme.colorScheme.onSurfaceVariant
    }
    Column(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(c.name, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            trader?.let { t ->
                val (vGlyph, vCol) = when (t.verdict) {
                    "follow" -> "✓" to ProfitGreen
                    "watch" -> "▲" to WarnAmber
                    else -> "✕" to LossRed
                }
                Surface(
                    shape = RoundedCornerShape(Radius.chip),
                    color = vCol.copy(alpha = 0.12f),
                    border = BorderStroke(1.dp, vCol.copy(alpha = 0.55f)),
                ) {
                    Text(
                        "$vGlyph ${com.golddesk.mobile.data.TraderWords.verdict(t.verdict)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = vCol,
                        maxLines = 1,
                        modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp),
                    )
                }
            }
            Surface(
                shape = RoundedCornerShape(Radius.chip),
                color = badgeColor.copy(alpha = 0.12f),
                border = BorderStroke(1.dp, badgeColor.copy(alpha = 0.45f)),
            ) {
                Text(badgeLabel, style = MaterialTheme.typography.labelSmall, color = badgeColor, maxLines = 1, modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp))
            }
        }
        // Backtest + recent-half trend right on the channel card so you immediately see what's working vs losing.
        trader?.let { t ->
            val recentColor = when {
                t.displaySumR < 0.0 -> LossRed
                t.displaySecondHalfR < 0.0 -> WarnAmber
                else -> ProfitGreen
            }
            val recentTag = when {
                t.displaySumR < 0.0 -> "Losing"
                t.displaySecondHalfR > t.displayFirstHalfR -> "Improving recently"
                t.displaySecondHalfR >= 0.0 -> "Holding recently"
                else -> "Cooling recently"
            }
            Text(
                "Backtest: ${com.golddesk.mobile.data.TraderWords.r(t.displaySumR)} · PF ${com.golddesk.mobile.data.TraderWords.profitFactor(t.displayProfitFactor)} · ${com.golddesk.mobile.data.TraderWords.winPct(t.displayWinPct)} · Recent half ${com.golddesk.mobile.data.TraderWords.r(t.displaySecondHalfR)} ($recentTag)",
                style = MaterialTheme.typography.bodySmall,
                color = recentColor,
            )
        }
        // Breakeven off is stored as a very large distance; say "off", not the number.
        val hasOwnRules = c.sourceRules.isNotEmpty()
        val breakeven = if (c.breakevenAtPips >= 100_000) "no breakeven" else "breakeven at +${c.breakevenAtPips.toInt()}"
        Hint(
            if (hasOwnRules) {
                "Default stop ${c.defaultStopPips.toInt()} pips · max ${c.maxLayers} layers · backtested base active"
            } else {
                "Default stop ${c.defaultStopPips.toInt()} pips · $breakeven · " +
                    if (c.trailingAllowed) "trails ${c.trailPips.toInt()} pips" else com.golddesk.mobile.data.TrailingLock.message(com.golddesk.mobile.BuildConfig.BRAND_NAME, c.name)
            },
        )
        // Its recent live record before its switch: judge both backtest and recent live fills.
        record?.let { r -> Text("Live ${channelRecordLine(r)}", style = MaterialTheme.typography.bodySmall, color = if (r.totalR < 0) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant) }
        record?.let(::channelRiskLine)?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        // Set to auto but held: the switch below would otherwise say "Auto"
        // while the engine is asking about every signal, which is the same
        // screen contradicting itself.
        held?.let {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ToneMark(Tone.CAUTION, WarnAmber, 12.dp)
                Text("Set to Auto but held: it asks you instead. $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
            }
        }
        // One switch, three positions, each a full thumb wide. The selected
        // one is ticked and filled, so which is on never rests on colour.
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            val modes = channelModes
            modes.forEachIndexed { i, (mode, label) ->
                SegmentedButton(
                    selected = c.mode == mode,
                    onClick = { if (c.mode != mode) onMode(mode) },
                    shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                    modifier = Modifier.heightIn(min = MinTap),
                ) { Text(if (mode == "auto" && c.mode == "auto" && held != null) "Auto (held)" else label, maxLines = 1) }
            }
        }
        // The full rules are one level down; what they do now is said here,
        // so there is no need to open them to know.
        SettingsLink("Trading rules", rulesSummary ?: "Targets, entries and layers", onRules)
        setupOffer?.let { SetupOfferCard(c.name, it, onApply = { onAcceptOffer(it) }, onDismiss = { onDismissOffer(it) }) }
        onUseBrandSetup?.let { SettingsLink("Use ${com.golddesk.mobile.BuildConfig.BRAND_NAME}'s setup", "The targets, stops and layers the brand's desk runs for this channel. Off, Ask me or Auto stays as it is.", it) }
    }
}

/**
 * An updated recommended setup for a channel the owner has set up their own
 * way: what it would change, line by line, and the choice to take it or not.
 * Taking it never changes Off, Ask me or Auto.
 */
@Composable
internal fun SetupOfferCard(channel: String, offer: com.golddesk.mobile.data.SetupStep.Offer, onApply: () -> Unit, onDismiss: () -> Unit) {
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.6f))) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text("An updated backtested setup is available for $channel", style = MaterialTheme.typography.titleSmall)
            Hint("You have changed this channel's rules, so it was not switched over. Applying it changes:")
            if (offer.changes.isEmpty()) Hint("Nothing this phone shows; only settings it does not display.")
            for (line in offer.changes) Text("• $line", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface)
            Hint("Off, Ask me or Auto stays as it is.")
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = onDismiss, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Keep mine") }
                Button(onClick = onApply, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Apply") }
            }
        }
    }
}

/**
 * A signal waiting for your answer: what the desk would do in one sentence,
 * the stop, targets and risk under it, then the channel's own words -- the
 * reading has to be checked against the message before it is agreed to.
 */
@Composable
internal fun PendingSignalCard(p: com.golddesk.mobile.data.CorePending, busy: String, quote: com.golddesk.mobile.data.CoreTick? = null, digits: Int = 2,
                               onDecide: (Boolean) -> Unit) {
    var expanded by remember(p.id) { mutableStateOf(false) }
    val (head, detail) = SignalWords.offer(p)
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.6f))) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                DirectionTag(p.plan.side != "sell", p.plan.side)
                Text(p.channel, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Text(head, style = MaterialTheme.typography.titleLarge)
            Text(detail, style = MaterialTheme.typography.bodyMedium, color = if (p.plan.overBudget || p.plan.stopAssumed) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant)
            // The same rail as the trade it becomes: its entries, stop, targets and the price now.
            val buy = p.plan.side != "sell"
            val now = quote?.let { if (buy) it.ask else it.bid } ?: 0.0
            Text("? " + SignalFeed.pendingStatus(p.plan, now, digits), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
            LevelRail(signalLevels(p.plan), now = now, entry = 0.0, buy = buy, digits = digits, height = 150.dp)
            QuotedMessage("The channel said", p.text.trim(), expanded) { expanded = !expanded }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(
                    enabled = busy.isEmpty(), onClick = { onDecide(false) },
                    modifier = Modifier.weight(1f).heightIn(min = MinTap),
                ) { Text("Decline") }
                Button(
                    enabled = busy.isEmpty(), onClick = { onDecide(true) },
                    modifier = Modifier.weight(1f).heightIn(min = MinTap),
                ) { Text(if (busy == p.id) "Placing…" else "Place trade") }
            }
        }
    }
}

/** The channel's message, set apart with a rule down its side like a quotation. */
@Composable
private fun QuotedMessage(label: String, text: String, expanded: Boolean, onToggle: () -> Unit) {
    val long = text.lines().size > 5 || text.length > 280
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min).clickable(enabled = long, onClick = onToggle)) {
        Box(Modifier.width(3.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outline))
        Column(Modifier.padding(start = 10.dp)) {
            Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(text, style = MaterialTheme.typography.bodyMedium, maxLines = if (expanded) Int.MAX_VALUE else 5, overflow = TextOverflow.Ellipsis)
            if (long) Text(if (expanded) "Show less" else "Show the whole message", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = 4.dp).heightIn(min = 32.dp))
        }
    }
}

// --- History: grouping, classification and the edit audit ---------------------

private fun signalOutcome(r: SignalRecord): String = r.result["outcome"]?.jsonPrimitive?.content.orEmpty()

private fun signalDetail(r: SignalRecord): String? =
    (r.result["summary"] ?: r.result["reason"] ?: r.result["what"])?.jsonPrimitive?.content

/** Which of the three lanes a signal's latest state belongs to. */
private fun signalCategory(r: SignalRecord): String {
    val outcome = signalOutcome(r)
    val detail = signalDetail(r)?.lowercase().orEmpty()
    return when {
        outcome == "withdrawn" || detail.contains("cancel") || detail.contains("replac") -> "Cancelled"
        outcome == "placed" || outcome == "managed" -> "Followed"
        else -> "Filtered"
    }
}


@Composable
private fun categoryColor(category: String): Color = when (category) {
    "Followed" -> ProfitGreen
    "Cancelled" -> WarnAmber
    else -> MaterialTheme.colorScheme.onSurfaceVariant
}

private val histTime = java.text.SimpleDateFormat("d MMM HH:mm", Locale.UK)

/**
 * One signal, all its edits in one place. The headline is the latest state;
 * an edited signal opens to its full change history so you can see exactly
 * what the channel changed and what the desk did at each step.
 */
private val zonePair = Regex("""(\d{3,6}(?:\.\d+)?)\s*[-–—]\s*(\d{3,6}(?:\.\d+)?)""")

private fun fmtP(v: Double): String = String.format(Locale.UK, "%.2f", v)

/**
 * For a filtered signal that named a price zone, did price ever reach it, and
 * if not, how close did it come and when? Answered from the M1 candles so you
 * can open your own chart at that minute and check by hand.
 */
private fun zoneMissLine(revs: List<SignalRecord>, xau: List<CoreBar>, btc: List<CoreBar>): String? {
    val m = zonePair.find(revs.last().message.text) ?: return null
    val a = m.groupValues[1].toDoubleOrNull() ?: return null
    val b = m.groupValues[2].toDoubleOrNull() ?: return null
    val lo = minOf(a, b); val hi = maxOf(a, b)
    val isBtc = hi > 20000
    val bars = if (isBtc) btc else xau
    if (bars.isEmpty()) return null
    val sinceSec = revs.first().receivedMs / 1000 - 60
    var best: Triple<Double, Long, Double>? = null // distance, barTimeSec, price
    for (bar in bars) {
        if (bar.time < sinceSec) continue
        if (bar.high >= lo && bar.low <= hi) {
            return "Price entered the ${fmtP(lo)}–${fmtP(hi)} zone at ${histTime.format(java.util.Date(bar.time * 1000))} — so this was filtered for another reason, not a zone miss."
        }
        val d = if (bar.high < lo) lo - bar.high else bar.low - hi
        val px = if (bar.high < lo) bar.high else bar.low
        if (best == null || d < best!!.first) best = Triple(d, bar.time, px)
    }
    val bst = best ?: return null
    val pips = if (isBtc) bst.first else bst.first * 10.0
    return "Never entered the ${fmtP(lo)}–${fmtP(hi)} zone. Closest ${fmtP(bst.third)} at ${histTime.format(java.util.Date(bst.second * 1000))}, missing by ${fmtP(bst.first)} (${pips.toInt()}p)."
}

@Composable
internal fun SignalHistoryCard(
    revs: List<SignalRecord>, xau: List<CoreBar> = emptyList(), btc: List<CoreBar> = emptyList(),
    /** The channel's follow-ups to this signal, each message's edits oldest first, oldest message first. */
    updates: List<List<SignalRecord>> = emptyList(),
    /** The signal itself while it still waits for an answer. */
    pending: com.golddesk.mobile.data.CorePending? = null,
    /** Its trade, while it is open. */
    basket: com.golddesk.mobile.data.SignalBasket? = null,
    positions: List<com.golddesk.mobile.data.CorePosition> = emptyList(),
    orders: List<com.golddesk.mobile.data.CoreOrder> = emptyList(),
    quote: com.golddesk.mobile.data.CoreTick? = null,
    digits: Int = 2,
) {
    val latest = revs.last()
    val cat = signalCategory(latest)
    var showText by remember(latest.id) { mutableStateOf(false) }
    var showAudit by remember(latest.id) { mutableStateOf(false) }
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surface) {
        Column(Modifier.padding(16.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text(
                    latest.message.channel + if (latest.message.source == null) " · Legacy source unknown" else "",
                    style = MaterialTheme.typography.labelLarge,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    histTime.format(java.util.Date(latest.receivedMs)) + if (revs.size > 1) " · edited ${revs.size - 1}×" else "",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Gap(6)
            // What the desk did, first and in one line: copied, waiting or
            // skipped and why. The mark carries it as well as the colour.
            val outcome = signalOutcome(latest)
            val buy = pending?.plan?.side?.let { it != "sell" } ?: basket?.side?.let { it != "sell" }
            val fill = SignalFeed.fill(basket, positions, orders)
            // Distance to an entry is measured at the price it fills at; a
            // trade's progress at the price it closes at.
            val entryNow = quote?.let { if (buy != false) it.ask else it.bid } ?: 0.0
            val exitNow = quote?.let { if (buy != false) it.bid else it.ask } ?: 0.0
            val mark = SignalWords.outcome(outcome).substringBefore(' ')
            Text("$mark ${SignalFeed.status(latest, pending, fill, entryNow, digits)}", style = MaterialTheme.typography.titleMedium, color = categoryColor(cat))
            // The status says why it was skipped; failures keep their full sentence.
            val why = if (outcome == "failed" || outcome == "uncertain")
                latest.result["reason"]?.jsonPrimitive?.content?.let(SignalWords::reason)
                else if (outcome == "ignored") null else signalDetail(latest)
            why?.takeIf { it.isNotBlank() }?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
            // Its levels on the same bar as a trade card: the open trade's
            // own, or the waiting signal's. A signal that is neither has no
            // levels the engine still holds, so none are drawn.
            if (buy != null) {
                val levels = basket?.let { SignalFeed.basketLevels(it, positions, orders) } ?: pending?.let { SignalFeed.planLevels(it.plan) }.orEmpty()
                Gap(6)
                SignalLevels(levels, now = if (basket != null) exitNow else entryNow, entry = fill?.price ?: 0.0, buy = buy, digits = digits)
            }
            if (updates.isNotEmpty()) {
                Gap(8)
                Text("Updates", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                for (u in updates) {
                    val r = u.last()
                    Row(Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(histTime.format(java.util.Date(u.first().receivedMs)), style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.width(76.dp))
                        Column(Modifier.weight(1f)) {
                            Text(SignalFeed.said(r.message.text).ifEmpty { "A message" }, style = MaterialTheme.typography.bodySmall,
                                maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text("→ " + SignalFeed.did(r), style = MaterialTheme.typography.labelSmall, color = categoryColor(signalCategory(r)))
                        }
                    }
                }
            }
            latest.message.replyTo?.let { Hint("A reply to message #$it") }
            if (cat == "Filtered") {
                zoneMissLine(revs, xau, btc)?.let { line ->
                    Gap(6)
                    val missed = line.startsWith("Never")
                    Surface(
                        Modifier.fillMaxWidth(),
                        shape = MaterialTheme.shapes.small,
                        color = (if (missed) WarnAmber else ProfitGreen).copy(alpha = 0.12f),
                    ) {
                        Text(
                            line,
                            Modifier.padding(8.dp),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (missed) WarnAmber else ProfitGreen,
                        )
                    }
                }
            }
            Gap(8)
            QuotedMessage("The channel said", latest.message.text.trim(), showText) { showText = !showText }
            if (revs.size > 1) {
                TextButton(onClick = { showAudit = !showAudit }, modifier = Modifier.heightIn(min = MinTap)) {
                    Text(if (showAudit) "Hide the edits" else "See all ${revs.size} versions")
                }
            }
            if (showAudit && revs.size > 1) {
                HorizontalDivider(Modifier.padding(vertical = 4.dp))
                Text("Every version, oldest first", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                revs.forEachIndexed { i, r ->
                    Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text(
                                "${i + 1}.  ${histTime.format(java.util.Date(r.receivedMs))}${if (i > 0) " · edit" else ""}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Text(SignalWords.outcome(signalOutcome(r)), style = MaterialTheme.typography.labelSmall, color = categoryColor(signalCategory(r)))
                        }
                        Text(r.message.text, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                        signalDetail(r)?.let { Text("→ $it", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    }
                }
            }
        }
    }
}

/** "30 days: 12 calls · 7 won, 4 lost (64%) · +3.2R", or how many are still running. */
internal fun channelRecordLine(r: com.golddesk.mobile.hub.HubChannelRecord): String {
    val closed = r.won + r.lost
    if (closed == 0) return "30 days: ${r.calls} call${if (r.calls == 1) "" else "s"}, none finished yet"
    val rate = r.winRate?.let { " (${(it * 100).roundToInt()}%)" }.orEmpty()
    val sign = if (r.totalR >= 0) "+" else "−"
    return "30 days: ${r.calls} calls · ${r.won} won, ${r.lost} lost$rate · $sign${"%.1f".format(kotlin.math.abs(r.totalR))}R"
}

/**
 * How rough the ride was, as eToro shows a trader's drawdown before you copy:
 * the worst fall from a high and the longest losing run. Null when nothing
 * has closed or the hub does not say.
 */
internal fun channelRiskLine(r: com.golddesk.mobile.hub.HubChannelRecord): String? {
    if (r.won + r.lost == 0 || (r.maxDrawdownR <= 0 && r.worstLosingRun <= 0)) return null
    val fall = "worst fall ${"%.1f".format(java.util.Locale.UK, r.maxDrawdownR)}R"
    val run = when (r.worstLosingRun) { 0 -> null; 1 -> "1 loss at most in a row"; else -> "${r.worstLosingRun} losses in a row at worst" }
    return listOfNotNull(fall, run).joinToString(" · ")
}

/** A signal's levels for the rail: its entry (or the zone its layers span), the stop and each target. */
internal fun signalLevels(plan: com.golddesk.mobile.data.CorePlan): List<Rail.Level> = buildList {
    val entries = plan.legs.map { it.entry }.filter { it > 0 }
    if (entries.size > 1) add(Rail.Level(entries.min(), Rail.Kind.ZONE, "zone", "${entries.size} layers", to = entries.max()))
    else entries.firstOrNull()?.let { add(Rail.Level(it, Rail.Kind.ENTRY, "entry")) }
    if (plan.stop > 0) add(Rail.Level(plan.stop, Rail.Kind.STOP, "stop", if (plan.stopAssumed) "ours" else "", Rail.Tone.DOWN))
    plan.targets.filter { it > 0 }.forEachIndexed { i, t -> add(Rail.Level(t, Rail.Kind.TARGET, "TP${i + 1}", "", Rail.Tone.UP)) }
}

/**
 * A signal's levels on one bar going across, with its stop and next target
 * under it: the same drawing and words as a trade card ([LevelBar]).
 */
@Composable
internal fun SignalLevels(levels: List<Rail.Level>, now: Double, entry: Double, buy: Boolean, digits: Int) {
    if (levels.isEmpty()) return
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        LevelBar(levels, now = now, entry = entry, buy = buy)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            val stop = levels.firstOrNull { it.kind == Rail.Kind.STOP }
            Text(if (stop == null) "No stop" else listOf("Stop " + tradePrice(stop.price, digits), stop.detail).filter { it.isNotBlank() }.joinToString(" · "),
                style = MaterialTheme.typography.labelMedium, color = if (stop == null) WarnAmber else LossRed, maxLines = 1)
            val from = now.takeIf { it > 0 } ?: entry.takeIf { it > 0 } ?: levels.firstOrNull { it.kind == Rail.Kind.ENTRY }?.price ?: 0.0
            // Nothing to measure from (a call at market, no live price): the first target, TP1.
            val next = if (from <= 0) levels.firstOrNull { it.kind == Rail.Kind.TARGET }
                else levels.filter { it.kind == Rail.Kind.TARGET && (it.price - from) * (if (buy) 1 else -1) > 0 }
                    .minByOrNull { kotlin.math.abs(it.price - from) }
            Text(next?.let { (if (it.name == "target") "Target " else "${it.name} ") + tradePrice(it.price, digits) }
                ?: if (levels.any { it.kind == Rail.Kind.TARGET }) "Past the targets" else "No target",
                style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}
