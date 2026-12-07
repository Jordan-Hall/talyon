package com.golddesk.mobile.orderflow

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.orderflow.sources.BROKER_DEPTH_LABEL
import com.golddesk.mobile.orderflow.sources.BrandGold
import com.golddesk.mobile.orderflow.sources.BrokerDepth
import com.golddesk.mobile.orderflow.sources.GoldConnectionTest
import com.golddesk.mobile.orderflow.sources.GoldContract
import com.golddesk.mobile.orderflow.sources.GoldCredentials
import com.golddesk.mobile.orderflow.sources.GoldOrderFlow
import com.golddesk.mobile.orderflow.sources.GoldOrderFlowRunner
import com.golddesk.mobile.orderflow.sources.GoldPrefs
import com.golddesk.mobile.orderflow.sources.GoldProvider
import com.golddesk.mobile.orderflow.sources.CmeMarket
import com.golddesk.mobile.orderflow.sources.GoldRoot
import com.golddesk.mobile.orderflow.sources.GoldRoute
import com.golddesk.mobile.orderflow.sources.GoldSettings
import com.golddesk.mobile.orderflow.sources.GoldSources
import com.golddesk.mobile.orderflow.sources.GoldStatus
import com.golddesk.mobile.orderflow.sources.VaultRead
import com.golddesk.mobile.ui.WarnAmber
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.format.DateTimeFormatter
import java.util.Locale

/** The plain-English promise shown wherever the member enters a key. */
const val GOLD_DATA_PROMISE =
    "You need your own real-time CME data subscription for non-professional use. " +
        "Your key stays on this phone, encrypted. It is never sent to our servers, so we never see it."

/** Gold order flow's sources as the chart sees them: which is chosen, which can be, and how it is doing. */
class GoldChoices(
    val market: CmeMarket,
    val route: GoldRoute,
    val feed: OrderFlowFeed?,
    val runner: GoldOrderFlowRunner?,
    val prefs: GoldPrefs,
    val brandAvailable: Boolean,
    val brokerAvailable: Boolean,
    val status: GoldStatus,
    val stopped: String?,
    val setRoute: (GoldRoute) -> Unit,
) {
    /** Something the member should know is wrong with their own data, or null. */
    fun problem(): String? = if (route != GoldRoute.OWN) null else stopped ?: (status as? GoldStatus.Failed)?.reason

    /** "Your own data (COMEX futures): dxFeed (dxLink), GCZ6 · Live". */
    fun liveWords(): String = when (route) {
        GoldRoute.OWN -> {
            val r = runner
            if (r == null) market.ownWords + ": not set up"
            else market.ownWords + ": " + r.source.provider.title + ", " + r.contract.engineSymbol + " · " + GoldStatus.words(status)
        }
        GoldRoute.BRAND -> route.words
        GoldRoute.BROKER -> BROKER_DEPTH_LABEL
    }
}

@Composable
fun rememberGoldChoices(market: CmeMarket, link: OrderFlowLink?, brandGoldOn: Boolean): GoldChoices {
    val context = LocalContext.current
    val settings = remember { GoldSettings(context) }
    val changes by GoldOrderFlow.changes.collectAsState()
    val prefs = remember(changes) { settings.load() }
    // The Keystore is read off the main thread.
    val runner by produceState<GoldOrderFlowRunner?>(null, market, prefs, changes) {
        // Never another market's runner while this one is being looked up.
        value = null
        value = withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.runner(context, prefs, market) }.getOrNull() }
    }
    val hubChanges by HubRuntime.changes.collectAsState()
    val hub = remember(hubChanges) { HubRuntime.session(context) }
    // The brand's licensed route: only when the brand has it on and the hub lists XAUUSD.
    val brandAvailable by produceState(false, market, hub, brandGoldOn, link) {
        value = if (!market.gold || !brandGoldOn || link == null || hub == null) false
        else runCatching { BrandGold.listsGold(hub.client.orderflow()) }.getOrDefault(false)
    }
    val idle = remember { MutableStateFlow<GoldStatus>(GoldStatus.Idle) }
    val noStop = remember { MutableStateFlow<String?>(null) }
    val status by (runner?.status ?: idle).collectAsState()
    val stopped by (runner?.stopped ?: noStop).collectAsState()
    val route = if (!market.gold) GoldRoute.OWN else when (prefs.route) {
        GoldRoute.BRAND -> if (brandAvailable) GoldRoute.BRAND else GoldRoute.OWN
        GoldRoute.BROKER -> if (BrokerDepth.AVAILABLE) GoldRoute.BROKER else GoldRoute.OWN
        GoldRoute.OWN -> GoldRoute.OWN
    }
    val feed: OrderFlowFeed? = when (route) {
        GoldRoute.OWN -> runner
        GoldRoute.BRAND -> link
        GoldRoute.BROKER -> null
    }
    return GoldChoices(
        market = market, route = route, feed = feed, runner = runner, prefs = prefs,
        brandAvailable = brandAvailable, brokerAvailable = BrokerDepth.AVAILABLE,
        status = status, stopped = stopped,
        setRoute = { r -> settings.save(prefs.copy(route = r)); GoldOrderFlow.changed() },
    )
}

/**
 * Order flow's settings sheet. On a gold chart it starts with where the data
 * comes from, and leads to "Connect your gold data".
 */
@Composable
fun OrderFlowSettingsSheet(of: OrderFlowChart) {
    val g = of.goldSources
    var connecting by remember { mutableStateOf(of.gold && g != null && g.runner == null && !g.brandAvailable) }
    if (connecting) {
        GoldDataSetup(onDone = { connecting = false }, market = of.market ?: CmeMarket.GOLD)
        return
    }
    Column {
        if (of.gold) GoldSourcePanel(of, onConnect = { connecting = true })
        OrderFlowSettingsPanel(of)
    }
}

/** Which source gold order flow uses, and which one is live. */
@Composable
fun GoldSourcePanel(of: OrderFlowChart, onConnect: () -> Unit) {
    val g = of.goldSources ?: return
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val name = g.market.title
        Text("Live $name Order Flow", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Text(
            (if (g.market.gold) "Spot Gold brokers" else "Brokers") + " don't send live order book volume. Live $name footprint & depth come from $name futures and automatically align with your chart's $name price.",
            style = MaterialTheme.typography.bodySmall, color = muted,
        )
        SourceRow(
            title = "Your own live $name feed",
            detail = g.runner?.let { "${it.source.provider.title.substringBefore(" (")} · Auto-roll (${it.contract.engineSymbol})" } ?: "Not set up yet — takes ~2 mins",
            selected = g.route == GoldRoute.OWN,
            onSelect = { g.setRoute(GoldRoute.OWN) },
        )
        Button(onClick = onConnect, modifier = Modifier.fillMaxWidth()) {
            Text(if (g.runner == null) "Set up live $name feed (~2 min)" else "Manage $name feed key")
        }
        if (g.brandAvailable) {
            SourceRow(
                title = GoldRoute.BRAND.words,
                detail = "Included live futures feed",
                selected = g.route == GoldRoute.BRAND,
                onSelect = { g.setRoute(GoldRoute.BRAND) },
            )
        }
        if (g.brokerAvailable) {
            SourceRow(
                title = BROKER_DEPTH_LABEL,
                detail = "Direct from your MT5 broker",
                selected = g.route == GoldRoute.BROKER,
                onSelect = { g.setRoute(GoldRoute.BROKER) },
            )
        }
        Text("● Status: " + g.liveWords(), style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold)
        g.problem()?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
        g.runner?.contract?.let { c ->
            val next = c.market.next(c)
            val on = c.market.rollDate(c).format(DateTimeFormatter.ofPattern("d MMM yyyy", Locale.UK))
            Text(
                "Tracking ${c.words} · switches automatically to ${next.words} on $on.",
                style = MaterialTheme.typography.bodySmall, color = muted,
            )
        }
        HorizontalDivider()
    }
}

@Composable
private fun SourceRow(title: String, detail: String, selected: Boolean, onSelect: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onSelect), verticalAlignment = Alignment.CenterVertically) {
        RadioButton(selected = selected, onClick = onSelect)
        Column(Modifier.weight(1f)) {
            Text((if (selected) "✓ " else "") + title, style = MaterialTheme.typography.bodyMedium)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/**
 * "Connect your gold data": pick a provider, enter what it needs, test it,
 * save it on this phone. Providers this app cannot use yet are listed with
 * the reason.
 */
@Composable
fun GoldConnectScreen(onDone: () -> Unit, market: CmeMarket = CmeMarket.GOLD) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val settings = remember { GoldSettings(context) }
    val saved = remember { settings.load() }
    // Databento first: anyone can sign up on its site, and the key never leaves the phone.
    var provider by remember { mutableStateOf(saved.provider?.takeIf { it.usable } ?: GoldProvider.DATABENTO) }
    var root by remember { mutableStateOf(saved.root) }
    val values = remember { mutableStateMapOf<String, String>() }
    var note by remember { mutableStateOf<String?>(null) }
    var result by remember { mutableStateOf<GoldConnectionTest.Result?>(null) }
    var busy by remember { mutableStateOf(false) }
    var hasSaved by remember { mutableStateOf(false) }
    val muted = MaterialTheme.colorScheme.onSurfaceVariant

    // What is saved for this provider, read from the Keystore off the main thread.
    LaunchedEffect(provider) {
        values.clear(); note = null; result = null
        val read = withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).read(provider) }.getOrNull() }
        when (read) {
            is VaultRead.Found -> { values.putAll(read.credentials.values); hasSaved = true }
            is VaultRead.Lost -> { note = read.why; hasSaved = false }
            else -> hasSaved = false
        }
    }

    fun credentials() = GoldCredentials(provider, values.toMap())
    fun contract(): GoldContract = market.active(root, GoldOrderFlow.today())

    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("Get ${market.label} order flow", style = MaterialTheme.typography.titleMedium)
        Text(GOLD_DATA_PROMISE, style = MaterialTheme.typography.bodyMedium)
        Text(
            "Your provider sends ${market.exchange} ${market.label} depth and trades straight to this phone. The order flow is worked out here.",
            style = MaterialTheme.typography.bodySmall, color = muted,
        )

        Text("1. Choose a provider", style = MaterialTheme.typography.labelLarge)
        for (p in GoldProvider.entries) {
            val usable = p.usable
            Row(
                Modifier.fillMaxWidth().then(if (usable) Modifier.clickable { provider = p } else Modifier),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = provider == p, onClick = { provider = p }, enabled = usable)
                Column(Modifier.weight(1f)) {
                    Text(
                        (if (provider == p) "✓ " else "") + p.title + if (usable) "" else " · not available",
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (usable) MaterialTheme.colorScheme.onSurface else muted,
                    )
                    Text(p.reason ?: p.blurb, style = MaterialTheme.typography.bodySmall, color = muted)
                }
            }
        }

        provider.site?.let { site ->
            Text("2. Sign up with ${provider.title}", style = MaterialTheme.typography.labelLarge)
            Text(provider.ask, style = MaterialTheme.typography.bodySmall, color = muted)
            OutlinedButton(onClick = { com.golddesk.mobile.ui.openLink(context, site) }) { Text("Open ${provider.title.substringBefore(" (")}'s site") }
            Text("Prices are set by ${provider.title.substringBefore(" (")} and paid to them; we take nothing.", style = MaterialTheme.typography.bodySmall, color = muted)
        }

        Text("3. Paste what they gave you", style = MaterialTheme.typography.labelLarge)
        Text("Contract", style = MaterialTheme.typography.labelMedium, color = muted)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (r in GoldRoot.entries) {
                if (r == GoldRoot.MGC && market.micro.isEmpty()) continue
                val words = if (market.gold) r.words else if (r == GoldRoot.GC) "Standard (${market.root})" else "Micro (${market.micro})"
                FilterChip(selected = root == r, onClick = { root = r }, label = { Text((if (root == r) "✓ " else "") + words) })
            }
        }
        Text("Uses ${contract().words}, the most traded month.", style = MaterialTheme.typography.bodySmall, color = muted)

        for (f in provider.fields) {
            OutlinedTextField(
                value = values[f.key] ?: "",
                onValueChange = { values[f.key] = it.trim(); result = null },
                label = { Text(f.label + if (f.optional) " (optional)" else "") },
                placeholder = { Text(f.default.ifBlank { f.hint }) },
                supportingText = { Text(f.hint) },
                singleLine = true,
                visualTransformation = if (f.secret) PasswordVisualTransformation() else VisualTransformation.None,
                keyboardOptions = KeyboardOptions(keyboardType = if (f.secret) KeyboardType.Password else KeyboardType.Uri),
                modifier = Modifier.fillMaxWidth(),
            )
        }

        note?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber) }

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(
                enabled = !busy && provider.usable,
                onClick = {
                    busy = true; result = null
                    val c = credentials()
                    val k = contract()
                    scope.launch {
                        result = GoldConnectionTest.run(GoldSources.create(c.provider), c, k)
                        busy = false
                    }
                },
            ) { Text(if (busy) "Testing…" else "Test connection") }
            Button(
                enabled = !busy && provider.usable,
                onClick = {
                    val c = credentials()
                    val missing = c.missing()
                    if (missing != null) {
                        note = "Enter your ${missing.label.lowercase(Locale.UK)} first."
                    } else scope.launch {
                        busy = true
                        val ok = withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).save(c) }.isSuccess }
                        if (ok) {
                            settings.save(GoldPrefs(route = GoldRoute.OWN, provider = provider, root = root))
                            GoldOrderFlow.changed()
                            hasSaved = true
                            note = null
                            busy = false
                            onDone()
                        } else {
                            note = "This phone could not encrypt your details, so nothing was saved."
                            busy = false
                        }
                    }
                },
            ) { Text("Save on this phone") }
        }
        result?.let { r ->
            val colour = if (r is GoldConnectionTest.Result.Ok) MaterialTheme.colorScheme.onSurface else WarnAmber
            Text(r.words, style = MaterialTheme.typography.bodyMedium, color = colour)
        }
        if (hasSaved) {
            TextButton(onClick = {
                scope.launch {
                    withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).clear(provider) } }
                    values.clear(); hasSaved = false
                    GoldOrderFlow.changed()
                    note = "Removed your ${provider.title} details from this phone."
                }
            }) { Text("Remove my ${provider.title} details from this phone") }
        }
        TextButton(onClick = onDone) { Text("Back to order flow settings") }
    }
}
