package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.AlertDraft
import com.golddesk.mobile.data.AlertInfo
import com.golddesk.mobile.data.AlertTrigger
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.PriceAlertSync
import com.golddesk.mobile.data.PriceAlertWords
import com.golddesk.mobile.hub.HubClient
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import com.golddesk.mobile.data.DefaultMarkets

/** The alert form's fields, as text so half-typed numbers are kept. */
internal data class AlertForm(
    val symbol: String,
    val type: String = "cross",
    val level: String = "",
    val direction: String = "either",
    val pct: String = "1",
    val windowMs: Long = 3_600_000,
    val event: String = "large_trade",
    val side: String = "mid",
    val every: Boolean = false,
    val cooldownMin: String = "1",
    /** How long until it expires, or null for never. */
    val expiresInMs: Long? = null,
    val note: String = "",
    val sound: String = "default",
    val paused: Boolean = false,
    val webhookUrl: String = "",
) {
    fun draft(now: Long): AlertDraft = AlertDraft(
        symbol = symbol.trim(),
        trigger = when (type) {
            "pct_move" -> AlertTrigger("pct_move", pct = pct.toDoubleOrNull(), windowMs = windowMs, direction = direction)
            "orderflow" -> AlertTrigger("orderflow", event = event)
            "cross" -> AlertTrigger("cross", level = level.toDoubleOrNull(), direction = direction)
            else -> AlertTrigger(type, level = level.toDoubleOrNull())
        },
        side = side,
        repeat = if (every) "every" else "once",
        cooldownMs = if (every) ((cooldownMin.toDoubleOrNull() ?: -1.0) * 60_000).toLong() else 60_000,
        expiresMs = expiresInMs?.let { now + it },
        note = note.trim().take(1000),
        sound = sound,
        paused = paused,
        webhookUrl = webhookUrl.trim().take(500),
    )

    companion object {
        fun of(a: AlertInfo, now: Long) = AlertForm(
            symbol = a.symbol, type = a.trigger.type, level = a.trigger.level?.toString().orEmpty(),
            direction = a.trigger.direction ?: "either", pct = a.trigger.pct?.toString() ?: "1",
            windowMs = a.trigger.windowMs ?: 3_600_000, event = a.trigger.event ?: "large_trade", side = a.side,
            every = a.repeat == "every", cooldownMin = (a.cooldownMs / 60_000.0).toString().removeSuffix(".0"),
            expiresInMs = a.expiresMs?.let { (it - now).coerceAtLeast(60_000) }, note = a.note, sound = a.sound, paused = a.paused,
            webhookUrl = a.webhookUrl,
        )
    }
}

/**
 * Price alerts: watch a level, a move or the order flow, and hear about it.
 *
 * Signed in to the brand, the list is the member's own on every device
 * (the hub keeps it); this phone's engine watches it with the broker's
 * prices, and the hub watches it with its own while the phone is off.
 */
@Composable
fun AlertsScreen(
    core: CoreClient?,
    hub: HubClient?,
    symbols: List<String>,
    livePrices: Map<String, Pair<Double, Double>>,
    contentPadding: PaddingValues,
    onDone: () -> Unit,
    onError: (Throwable) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    var alerts by remember(core, hub) { mutableStateOf<List<AlertInfo>>(emptyList()) }
    var loaded by remember(core, hub) { mutableStateOf(false) }
    var orderflow by remember(core, hub) { mutableStateOf(false) }
    // Never one button per broker symbol: see PriceAlertWords.formMarkets.
    val brand = rememberMarkets(symbols)
    val offered = remember(symbols, brand, livePrices.keys) { (PriceAlertWords.formMarkets(symbols, brand.symbols, livePrices.keys) + com.golddesk.mobile.data.BrandSymbols.indices(symbols, brand.allowed).values).distinct() }
    var form by remember(core, hub) { mutableStateOf(AlertForm(offered.firstOrNull() ?: DefaultMarkets.FIRST)) }
    var editing by remember(core, hub) { mutableStateOf<String?>(null) }
    var more by remember { mutableStateOf(false) }
    var busy by remember(core, hub) { mutableStateOf(false) }
    // The assistant's "alert at 3950": the form opens filled with what was said, and saving is the one tap.
    val spoken = AssistantBus.alert
    LaunchedEffect(spoken) {
        val a = spoken ?: return@LaunchedEffect
        AssistantBus.alert = null
        form = AlertForm(
            symbol = a.symbol?.let { resolveAssistantSymbol(it, brand, symbols) } ?: form.symbol,
            type = when (a.above) { true -> "above"; false -> "below"; null -> "cross" },
            level = AssistantModels.num(a.price),
        )
        editing = null
    }

    var onDrawings by remember { mutableStateOf<List<com.golddesk.mobile.data.SmartAlertDto>>(emptyList()) }
    suspend fun refresh() {
        try {
            val list = PriceAlertSync.pull(hub, core)
            alerts = list.alerts; orderflow = list.orderflow; loaded = true
            // Alerts on drawings live in the engine only; an older engine has none.
            onDrawings = try { core?.smartAlerts().orEmpty() } catch (c: CancellationException) { throw c } catch (_: Exception) { onDrawings }
        } catch (cancelled: CancellationException) { throw cancelled } catch (error: Throwable) { onError(error) }
    }

    LaunchedEffect(core, hub, lifecycle) {
        if (core == null && hub == null) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) { refresh(); com.golddesk.mobile.engine.visibleDelay(15_000) }
        }
    }

    fun act(work: suspend () -> Unit) {
        busy = true
        scope.launch {
            try { work(); refresh() } catch (c: CancellationException) { throw c } catch (e: Throwable) { onError(e) }
            busy = false
        }
    }

    val now = System.currentTimeMillis()
    val draft = form.draft(now)
    val problem = PriceAlertWords.problem(draft)
    val live = livePrices[form.symbol]
    val mid = live?.let { (it.first + it.second) / 2.0 }

    Column(
        modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(contentPadding).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row {
            Text("Price alerts", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
            TextButton(onClick = onDone) { Text("Back") }
        }
        Text(
            "Tells you when a market reaches a price, moves by a percentage or shows big order flow. Long-press a price on the chart to add one there.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (core == null && hub == null) {
            Text("Sign in or connect an MT5 account to use price alerts.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            return@Column
        }

        val markets = (offered + form.symbol).distinct()
        if (markets.size in 2..4) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                markets.forEachIndexed { i, name ->
                    SegmentedButton(selected = form.symbol == name, onClick = { form = form.copy(symbol = name) },
                        shape = SegmentedButtonDefaults.itemShape(i, markets.size)) { Text(PriceAlertWords.market(name), maxLines = 1) }
                }
            }
        } else if (markets.size > 4) {
            // More than a row holds: one control that opens the list.
            var picking by remember { mutableStateOf(false) }
            Box {
                OutlinedButton(onClick = { picking = true }, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
                    Text("Market: ${PriceAlertWords.market(form.symbol)} ▾")
                }
                DropdownMenu(expanded = picking, onDismissRequest = { picking = false }) {
                    markets.forEach { name ->
                        DropdownMenuItem(text = { Text((if (name == form.symbol) "✓ " else "") + PriceAlertWords.market(name)) },
                            onClick = { picking = false; form = form.copy(symbol = name) })
                    }
                }
            }
        }
        mid?.let { Text("${PriceAlertWords.market(form.symbol)} now ${price(it, form.symbol)}", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }

        val types = buildList {
            add("above" to "Above"); add("below" to "Below"); add("cross" to "Crosses"); add("pct_move" to "% move")
            if ((orderflow && form.symbol.uppercase().startsWith("BTC")) || form.type == "orderflow") add("orderflow" to "Order flow")
        }
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            types.forEachIndexed { i, (value, label) ->
                SegmentedButton(selected = form.type == value, onClick = { form = form.copy(type = value) },
                    shape = SegmentedButtonDefaults.itemShape(i, types.size)) { Text(label) }
            }
        }
        when (form.type) {
            "pct_move" -> {
                OutlinedTextField(form.pct, { form = form.copy(pct = it) }, label = { Text("Move (%)") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
                val windows = listOf(300_000L to "5 min", 900_000L to "15 min", 3_600_000L to "1 hour", 14_400_000L to "4 hours", 86_400_000L to "1 day")
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    windows.forEachIndexed { i, (ms, label) ->
                        SegmentedButton(selected = form.windowMs == ms, onClick = { form = form.copy(windowMs = ms) },
                            shape = SegmentedButtonDefaults.itemShape(i, windows.size)) { Text(label) }
                    }
                }
            }
            "orderflow" -> {
                val events = listOf("large_trade" to "Large trade", "sweep" to "Sweep", "iceberg" to "Iceberg")
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    events.forEachIndexed { i, (value, label) ->
                        SegmentedButton(selected = form.event == value, onClick = { form = form.copy(event = value) },
                            shape = SegmentedButtonDefaults.itemShape(i, events.size)) { Text(label) }
                    }
                }
            }
            else -> {
                val levelValue = form.level.toDoubleOrNull()
                OutlinedTextField(form.level, { form = form.copy(level = it) }, label = { Text("Price level") }, singleLine = true,
                    isError = form.level.isNotBlank() && (levelValue == null || levelValue <= 0),
                    supportingText = mid?.let { m -> levelValue?.let { { Text("${fmt(((it - m) / m) * 100, 2)}% from here") } } },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
            }
        }
        if (form.type == "cross" || form.type == "pct_move") {
            val dirs = listOf("either" to "Either way", "up" to "▲ Up", "down" to "▼ Down")
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                dirs.forEachIndexed { i, (value, label) ->
                    SegmentedButton(selected = form.direction == value, onClick = { form = form.copy(direction = value) },
                        shape = SegmentedButtonDefaults.itemShape(i, dirs.size)) { Text(label) }
                }
            }
        }
        Row {
            Checkbox(checked = form.every, onCheckedChange = { form = form.copy(every = it) })
            Column(Modifier.padding(top = 8.dp)) {
                Text("Every time", style = MaterialTheme.typography.bodyLarge)
                Text("Off: alerts once, then stops. On: alerts each time, with a pause between.", style = MaterialTheme.typography.bodySmall)
            }
        }
        if (form.every) {
            OutlinedTextField(form.cooldownMin, { form = form.copy(cooldownMin = it) }, label = { Text("Pause between alerts (minutes)") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
        }
        OutlinedTextField(form.note, { form = form.copy(note = it.take(1000)) }, label = { Text("Note (optional)") }, singleLine = true, modifier = Modifier.fillMaxWidth())

        TextButton(onClick = { more = !more }) { Text(if (more) "Fewer options" else "More options") }
        if (more) {
            Text("Quote", style = MaterialTheme.typography.titleSmall)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                listOf("bid" to "Bid", "mid" to "Mid", "ask" to "Ask").forEachIndexed { i, (value, label) ->
                    SegmentedButton(selected = form.side == value, onClick = { form = form.copy(side = value) },
                        shape = SegmentedButtonDefaults.itemShape(i, 3)) { Text(label) }
                }
            }
            Text("Expires", style = MaterialTheme.typography.titleSmall)
            val expiries = listOf<Pair<Long?, String>>(null to "Never", 3_600_000L to "1 hour", 86_400_000L to "1 day", 604_800_000L to "1 week")
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                expiries.forEachIndexed { i, (ms, label) ->
                    SegmentedButton(selected = form.expiresInMs == ms, onClick = { form = form.copy(expiresInMs = ms) },
                        shape = SegmentedButtonDefaults.itemShape(i, expiries.size)) { Text(label) }
                }
            }
            Text("Sound", style = MaterialTheme.typography.titleSmall)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                PriceAlertWords.SOUNDS.forEachIndexed { i, value ->
                    SegmentedButton(selected = form.sound == value, onClick = { form = form.copy(sound = value) },
                        shape = SegmentedButtonDefaults.itemShape(i, PriceAlertWords.SOUNDS.size)) { Text(value.replaceFirstChar { it.uppercase() }) }
                }
            }
            OutlinedTextField(
                form.webhookUrl,
                { form = form.copy(webhookUrl = it.take(500)) },
                label = { Text("Webhook URL (optional, https://)") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (problem != null && (form.level.isNotBlank() || form.type != "cross")) {
            Text(problem, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        }
        Button(
            onClick = {
                val id = editing
                act { PriceAlertSync.save(hub, core, id, draft); editing = null; form = AlertForm(form.symbol) }
            },
            enabled = problem == null && !busy,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
        ) { Text(if (busy) (if (editing != null) "Saving…" else "Adding…") else if (editing != null) "Save alert" else "Add alert") }
        if (editing != null) OutlinedButton(onClick = { editing = null; form = AlertForm(form.symbol) }, modifier = Modifier.fillMaxWidth()) { Text("Cancel") }

        Text("Your alerts", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
        when {
            !loaded -> Text("Loading your alerts…", color = MaterialTheme.colorScheme.onSurfaceVariant)
            alerts.isEmpty() -> Text("No price alerts yet. Choose a market and a price above, then Add alert, or long-press a price on the chart.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            else -> alerts.forEach { alert ->
                val swipeActions = buildList {
                    add(SwipeRevealAction.edit { editing = alert.id; form = AlertForm.of(alert, System.currentTimeMillis()) })
                    if (alert.status == "watching" || alert.status == "paused") {
                        add(SwipeRevealAction.pauseToggle(alert.paused) {
                            act { PriceAlertSync.save(hub, core, alert.id, alert.draft().copy(paused = !alert.paused)) }
                        })
                    }
                    add(SwipeRevealAction.delete { act { PriceAlertSync.delete(hub, core, alert.id) } })
                }
                SwipeRevealRow(actions = swipeActions, enabled = !busy) {
                    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant), modifier = Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(PriceAlertWords.describe(alert.symbol, alert.trigger) { price(it, alert.symbol) }, fontWeight = FontWeight.Bold)
                            Text(
                                "${PriceAlertWords.status(alert)} · ${if (alert.repeat == "once") "Once" else "Every time"} · fired ${if (alert.firedCount == 1L) "once" else "${alert.firedCount} times"}",
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            if (alert.note.isNotBlank()) Text(alert.note, style = MaterialTheme.typography.bodySmall)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                TextButton(enabled = !busy, onClick = { editing = alert.id; form = AlertForm.of(alert, System.currentTimeMillis()) }) { Text("Edit") }
                                if (alert.status == "watching" || alert.status == "paused") {
                                    TextButton(enabled = !busy, onClick = { act { PriceAlertSync.save(hub, core, alert.id, alert.draft().copy(paused = !alert.paused)) } }) {
                                        Text(if (alert.paused) "Resume alert" else "Pause alert")
                                    }
                                }
                                TextButton(enabled = !busy, onClick = { act { PriceAlertSync.delete(hub, core, alert.id) } }) { Text("Remove") }
                            }
                        }
                    }
                }
            }
        }
        if (onDrawings.isNotEmpty()) {
            Text("On your drawings", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
            onDrawings.forEach { a ->
                Row(Modifier.fillMaxWidth(), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("${PriceAlertWords.market(a.symbol)}, ${a.note.ifBlank { "drawing" }.lowercase()}", fontWeight = FontWeight.Medium)
                        Text(when { a.paused && a.oneShot -> "Off. Set it again from the drawing."; a.paused -> "Paused"; else -> "Watching while the app is connected" },
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    TextButton(enabled = !busy, onClick = { act { core?.deleteSmartAlert(a.id) } }) { Text("Remove") }
                }
            }
        }
        if (hub != null) {
            Text(PriceAlertWords.backstop(BuildConfig.BRAND_NAME), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            Text("Sign in to ${BuildConfig.BRAND_NAME} to have these alerts on every device, and watched while your phone is off.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Spacer(Modifier.height(24.dp))
    }
}
