package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubSignal
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.StreamStatus
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private val hubTime = SimpleDateFormat("d MMM HH:mm", Locale.UK)

/** How the cloud signal feed is doing, in one plain line. */
fun hubStreamWords(status: StreamStatus): String = when (status) {
    StreamStatus.Live -> "● Live: signals arrive the moment channels post them"
    StreamStatus.Connecting -> "… Connecting to live signal feed"
    StreamStatus.Waiting -> "▲ Reconnecting: missed signals catch up once back online"
    StreamStatus.Stopped -> "○ Not connected: open the app service to receive live signals"
}

/**
 * A signal from the brand's hub, laid out like a waiting desk signal (the
 * direction tag, the sentence, the detail, the channel's own words) with a
 * source line saying where it came from. There is no Place trade button: the
 * hub tells you, the engine you connect trades.
 */
@Composable
internal fun HubSignalCard(s: HubSignal, status: String? = null, pinned: com.golddesk.mobile.hub.HubPinned? = null) {
    var expanded by remember(s.id) { mutableStateOf(false) }
    val (head, detail) = HubWords.signal(s)
    Surface(
        Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                HubWords.buy(s)?.let { DirectionTag(it, if (it) "buy" else "sell") }
                Text(
                    HubWords.source(s, BuildConfig.BRAND_NAME), style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Text(hubTime.format(Date(s.atMs.takeIf { it > 0 } ?: s.receivedMs)), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(head, style = MaterialTheme.typography.titleLarge)
            // What your engine did with it, when it was given it: copied, waiting or skipped and why.
            status?.let { Text(it, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary) }
            if (detail.isNotBlank()) {
                Text(detail, style = MaterialTheme.typography.bodyMedium, color = if (s.call != null && s.call.stop == null) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // Its levels on the same bar as a trade card. The hub sends no live
            // price, so the bar shows where the levels sit, not where price is.
            val buy = HubWords.buy(s)
            if (s.call != null && buy != null) SignalLevels(SignalFeed.hubLevels(s.call), now = 0.0, entry = 0.0, buy = buy, digits = 2)
            // The channel's pinned rules, when the hub read any: shown only, never traded on.
            PinnedRuleLine(pinned)
            if (s.voice) Text("▲ From a voice note: check the numbers against the channel.", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
            val text = s.text.trim()
            if (text.isNotEmpty()) {
                val long = text.lines().size > 5 || text.length > 280
                Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min).clickable(enabled = long) { expanded = !expanded }) {
                    Box(Modifier.width(3.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outline))
                    Column(Modifier.padding(start = 10.dp)) {
                        Text("The channel said", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(text, style = MaterialTheme.typography.bodyMedium, maxLines = if (expanded) Int.MAX_VALUE else 5, overflow = TextOverflow.Ellipsis)
                        if (long) Text(if (expanded) "Show less" else "Show the whole message", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = 4.dp).heightIn(min = 32.dp))
                    }
                }
            }
        }
    }
}

/** The hub's signals as a section of a list: a title, the stream's state, then the cards. */
internal fun LazyListScope.hubSignalItems(signals: List<HubSignal>, status: StreamStatus, limit: Int = 30,
                                          /** Each channel's pinned rules by channel id, from the hub's channel list. */
                                          pinned: Map<Long, com.golddesk.mobile.hub.HubPinned?> = emptyMap(),
                                          /** Each signal's status line from the engine's journal; null when it has none. */
                                          signalStatus: (HubSignal) -> String? = { null }) {
    item {
        SectionTitle("Shared signal channels")
        Hint(hubStreamWords(status))
        if (signals.isEmpty()) Hint("Signals from your enabled channels appear here the instant they are posted.")
    }
    items(signals.take(limit), key = { "hub-${it.messageKey}" }) { HubSignalCard(it, signalStatus(it), PinnedRules.forChannel(it.channelId, pinned)) }
}

/** Signals when there is no engine yet, only the brand's hub: its signals alone. */
@Composable
internal fun HubOnlySignalsScreen(hub: HubSession, contentPadding: PaddingValues, onOpenEngine: () -> Unit) {
    val signals by hub.signals.collectAsState()
    val status by hub.streamStatus.collectAsState()
    val pinned by hub.pinned.collectAsState()
    LaunchedEffect(hub) { hub.refreshPinned() }
    LazyColumn(
        Modifier.fillMaxSize().padding(contentPadding),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        hubSignalItems(signals, status, limit = 100, pinned = pinned)
        item {
            Gap(8)
            Hint("To trade these, connect your MT5 account. Until then the app only tells you.")
            SettingsLink("Connect an MT5 account", "Not connected: nothing trades", onOpenEngine)
        }
    }
}
