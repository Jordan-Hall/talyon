package com.golddesk.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.ClientLog
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Timing
import androidx.compose.runtime.collectAsState
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * What this app has reported to the engine: crashes, errors it showed you, and
 * warnings. Reading them here means a problem can be diagnosed with the phone
 * in your hand rather than at the desk.
 */
@Composable
fun LogScreen(session: CoreSession, contentPadding: PaddingValues, onError: (Throwable) -> Unit) {
    var entries by remember { mutableStateOf<List<ClientLog>>(emptyList()) }
    var level by remember { mutableStateOf("all") }
    val fmt = remember { SimpleDateFormat("dd MMM HH:mm:ss", Locale.UK) }

    LaunchedEffect(session, session.connected) {
        runCatching { session.client.logs(200) }
            .onSuccess { entries = it.reversed() }
            .onFailure { if (!com.golddesk.mobile.data.Reporter.isTransientLoopbackFailure(it)) onError(it) }
    }
    val shown = entries.filter { level == "all" || it.level == level }

    LazyColumn(Modifier.fillMaxSize().padding(contentPadding), contentPadding = PaddingValues(horizontal = 20.dp, vertical = 8.dp)) {
        item { SpeedPanel(session) }
        item { DeskServicesPanel() }
        item {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                for ((k, label) in listOf("all" to "All", "crash" to "Crashes", "error" to "Errors", "warn" to "Warnings")) {
                    FilterChip(selected = level == k, onClick = { level = k }, label = { Text(label) }, modifier = Modifier.padding(end = 6.dp))
                }
            }
            if (shown.isEmpty()) { Gap(16); Hint("Nothing reported. That is the good outcome.") }
        }
        items(shown) { e ->
            var open by remember(e.timeMs, e.message) { mutableStateOf(false) }
            Column(Modifier.fillMaxWidth().clickable { open = !open }.padding(vertical = 8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        e.level.uppercase(),
                        style = MaterialTheme.typography.labelSmall,
                        color = when (e.level) { "crash" -> LossRed; "error" -> LossRed; "warn" -> WarnAmber; else -> MaterialTheme.colorScheme.onSurfaceVariant },
                    )
                    Text("  ${fmt.format(Date(e.timeMs))}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Text(e.message, style = MaterialTheme.typography.bodyMedium, maxLines = if (open) 20 else 2, overflow = TextOverflow.Ellipsis)
                if (open && e.detail.isNotBlank()) {
                    Gap(4)
                    Text(e.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (e.client.isNotBlank()) Text(e.client, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.3f))
        }
    }
}

/**
 * For the platform's owners: each piece of the desk on the server and whether
 * it is up. Hidden for everyone else (the hub answers them 403).
 */
@Composable
private fun DeskServicesPanel() {
    val context = androidx.compose.ui.platform.LocalContext.current
    var services by remember { mutableStateOf<List<com.golddesk.mobile.hub.HubService>>(emptyList()) }
    var speed by remember { mutableStateOf<List<com.golddesk.mobile.hub.HubSpeed>>(emptyList()) }
    LaunchedEffect(Unit) {
        val hub = com.golddesk.mobile.hub.HubRuntime.session(context) ?: return@LaunchedEffect
        while (true) {
            runCatching { hub.client.services() }.onSuccess { services = it }
            runCatching { hub.client.speed(24) }.onSuccess { speed = it }
            com.golddesk.mobile.engine.visibleDelay(30_000)
        }
    }
    if (services.isEmpty()) return
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        SectionTitle("Desk services")
        for (s in services) {
            val name = when (s.service) { "desk" -> "Desk engine"; "watcher" -> "Telegram watcher"; "strategies" -> "BTC and gold strategies"; else -> s.service }
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 4.dp)) {
                ToneMark(if (s.up) Tone.OK else Tone.ALARM, if (s.up) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error, 10.dp)
                Text(
                    if (s.up) "  $name: up" else "  $name: down · ${s.detail}",
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (s.up) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error,
                )
            }
        }
        // Across every phone, the last 24 hours: the step to fix first is the slowest.
        if (speed.isNotEmpty()) {
            Text("Speed across phones, last 24 h", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 8.dp))
            val names = mapOf("order" to "Orders", "to_hub" to "Channel to hub", "to_phone" to "Hub to phone", "price_age" to "Price age")
            for (s in speed.filter { it.kind != "price_age" || it.who == "all" }) {
                val who = if (s.who == "all") "all" else s.who
                Text(
                    "${names[s.kind] ?: s.kind} · $who: typical ${Timing.words(s.p50Ms)}, worst ${Timing.words(s.p95Ms)} (${s.count})",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (s.who == "all") MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        HorizontalDivider(Modifier.padding(top = 8.dp))
    }
}

/** How fast it is right now: price age, orders, signals. On the phone itself, so "instant" can be checked. */
@Composable
private fun SpeedPanel(session: CoreSession) {
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { now = System.currentTimeMillis(); com.golddesk.mobile.engine.visibleDelay(1000) } }
    val orders by Timing.orders.collectAsState()
    val signals by Timing.signals.collectAsState()
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        SectionTitle("Speed")
        val prices = session.quotes.values.sortedBy { it.symbol }
        Text(
            if (prices.isEmpty()) "Prices: none yet"
            else "Price age: " + prices.joinToString(", ") { "${it.symbol} ${Timing.words((now - it.timeMs).coerceAtLeast(0))}" },
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            Timing.describe(orders.map { it.ms })?.let { "Orders to the broker's answer: $it (${orders.size} recent)" }
                ?: "Orders: none sent from this phone yet",
            style = MaterialTheme.typography.bodyMedium,
        )
        val toHub = Timing.describe(signals.mapNotNull { it.toHubMs })
        val toPhone = Timing.describe(signals.mapNotNull { it.toPhoneMs })
        Text(
            if (signals.isEmpty()) "Signals: none received yet"
            else listOfNotNull(toHub?.let { "channel post to hub $it" }, toPhone?.let { "hub to this phone $it" }).joinToString("; ").let { "Signals: $it" },
            style = MaterialTheme.typography.bodyMedium,
        )
        Hint("A channel's post time is whole seconds, so up to a second of \"post to hub\" is rounding.")
        BrokerStages(session)
        HorizontalDivider(Modifier.padding(top = 8.dp))
    }
}

/** Where an order's time goes, stage by stage, as the engine measured it (3.14). */
@Composable
private fun BrokerStages(session: CoreSession) {
    var timings by remember { mutableStateOf<kotlinx.serialization.json.JsonObject?>(null) }
    LaunchedEffect(session) {
        while (true) {
            timings = runCatching { session.client.orderTimings() }.getOrNull()
            com.golddesk.mobile.engine.visibleDelay(10_000)
        }
    }
    val t = timings ?: return
    val orders = (t["orders"] as? kotlinx.serialization.json.JsonArray).orEmpty()
    if (orders.isEmpty()) return
    val summary = t["summary"] as? kotlinx.serialization.json.JsonObject
    val names = linkedMapOf("queue" to "waiting for the broker link", "link_check" to "link check", "send" to "sending",
        "broker_ack" to "broker's first answer", "to_result" to "first answer to final result", "total" to "total")
    fun ms(o: kotlinx.serialization.json.JsonObject?, key: String): Long? =
        (o?.get(key) as? kotlinx.serialization.json.JsonPrimitive)?.content?.toLongOrNull()
    Text("Order stages at the broker (${orders.size} recent)", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 8.dp))
    for ((key, words) in names) {
        val s = summary?.get(key) as? kotlinx.serialization.json.JsonObject ?: continue
        val median = ms(s, "median") ?: continue
        Text("${words.replaceFirstChar { it.uppercase() }}: typical ${Timing.words(median)}, slowest ${Timing.words(ms(s, "max") ?: median)}", style = MaterialTheme.typography.bodySmall)
    }
    for (o in orders.takeLast(5).reversed()) {
        val order = o as? kotlinx.serialization.json.JsonObject ?: continue
        val kind = (order["kind"] as? kotlinx.serialization.json.JsonPrimitive)?.content.orEmpty()
        val outcome = (order["outcome"] as? kotlinx.serialization.json.JsonPrimitive)?.content.orEmpty()
        val parts = listOf("start_ms" to "queued", "sent_ms" to "sent", "first_ack_ms" to "answered", "result_ms" to "result")
            .mapNotNull { (k, w) -> ms(order, k)?.let { "$w ${Timing.words(it)}" } }
        Text("$kind $outcome: ${parts.joinToString(", ")}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Hint("Each time is from when the engine handed the order to the broker link. A slow \"first answer\" is the broker; a slow \"waiting\" is the link being busy.")
}
