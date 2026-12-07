package com.golddesk.mobile.orderflow

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.orderflow.sources.GoldConnectionTest
import com.golddesk.mobile.orderflow.sources.GoldCredentials
import com.golddesk.mobile.orderflow.sources.GoldDataGuide
import com.golddesk.mobile.orderflow.sources.GoldOrderFlow
import com.golddesk.mobile.orderflow.sources.GoldPrefs
import com.golddesk.mobile.orderflow.sources.CmeMarket
import com.golddesk.mobile.orderflow.sources.GoldRoute
import com.golddesk.mobile.orderflow.sources.GoldSettings
import com.golddesk.mobile.orderflow.sources.GoldSignup
import com.golddesk.mobile.orderflow.sources.GoldSources
import com.golddesk.mobile.orderflow.sources.VaultRead
import com.golddesk.mobile.ui.WarnAmber
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.Instant

/**
 * Gold data setup: the guided steps, with a way to the plain key form for a
 * member who already has a key. Used from the order flow settings sheet and
 * from Settings.
 */
@Composable
fun GoldDataSetup(onDone: () -> Unit, market: CmeMarket = CmeMarket.GOLD) {
    var advanced by remember { mutableStateOf(false) }
    if (advanced) {
        Column {
            GoldConnectScreen(onDone = { advanced = false }, market = market)
        }
    } else {
        GoldSetupGuide(onDone = onDone, onAdvanced = { advanced = true }, market = market)
    }
}

/** Non-technical 3-step guide: why Gold needs an extra feed → sign up → paste key & activate. */
@Composable
fun GoldSetupGuide(onDone: () -> Unit, onAdvanced: () -> Unit, market: CmeMarket = CmeMarket.GOLD) {
    val name = market.title
    val context = LocalContext.current
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val settings = remember { GoldSettings(context) }
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    var step by remember { mutableStateOf(1) }
    var choice by remember { mutableStateOf(GoldDataGuide.recommended) }
    val values = remember { mutableStateMapOf<String, String>() }
    var result by remember { mutableStateOf<GoldConnectionTest.Result?>(null) }
    var busy by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(choice) {
        values.clear(); result = null
        val read = withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).read(choice.provider) }.getOrNull() }
        if (read is VaultRead.Found) values.putAll(read.credentials.values)
        if (read is VaultRead.Lost) note = read.why
    }

    // A provider's whole message fills the address and the token together.
    fun fill(key: String, text: String) {
        val both = if (choice.provider.fields.any { it.key == "endpoint" }) GoldDataGuide.splitPasted(text) else null
        if (both != null) {
            values["endpoint"] = both.first
            values["token"] = both.second
        } else values[key] = text
    }

    fun credentials() = GoldCredentials(choice.provider, values.toMap())
    val contract = market.active(settings.load().root, GoldOrderFlow.today())

    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("Live $name Order Flow", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
        Text(
            when (step) {
                1 -> "Step 1 of 3 · Choose your data provider"
                2 -> "Step 2 of 3 · Get your key"
                3 -> "Step 3 of 3 · Paste key & activate"
                else -> if (result is GoldConnectionTest.Result.Ok) "Live $name volume ready" else "Key saved"
            },
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.primary,
        )

        when (step) {
            1 -> {
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text("Why $name needs an extra feed", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text(
                            (if (market.gold) "Forex brokers only send spot Gold price — not" else "Brokers only send their own $name price, not") + " live buyer/seller order volume. Connect a real-time futures feed once and the app lines it up with your $name chart automatically. Your key stays encrypted on this phone." +
                                if (market.gold) "" else " $name is on ${market.exchange}. Your provider may bill each exchange separately, so check that ${market.exchange} depth is included.",
                            style = MaterialTheme.typography.bodySmall,
                            color = muted,
                        )
                    }
                }
                ChoiceCard("Fastest setup", GoldDataGuide.recommended, choice == GoldDataGuide.recommended) { choice = GoldDataGuide.recommended }
                ChoiceCard("Alternative", GoldDataGuide.alternative, choice == GoldDataGuide.alternative) { choice = GoldDataGuide.alternative }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { step = 2 }, modifier = Modifier.weight(1f)) { Text("Show me how") }
                    OutlinedButton(onClick = { step = 3 }, modifier = Modifier.weight(1f)) { Text("I have a key") }
                }
            }
            2 -> {
                Text("Sign up on ${choice.provider.title.substringBefore(" (")}", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text("Plan: ${choice.plan}", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                choice.steps.forEachIndexed { i, s -> Text("${i + 1}. $s", style = MaterialTheme.typography.bodyMedium) }
                Text("Select non-professional / personal trader when asked: ${choice.declaration}", style = MaterialTheme.typography.bodySmall, color = muted)
                Text(choice.price, style = MaterialTheme.typography.bodySmall, color = muted)
                OutlinedButton(onClick = { com.golddesk.mobile.ui.openLink(context, choice.link) }, modifier = Modifier.fillMaxWidth()) {
                    Text("Open ${choice.provider.title.substringBefore(" (")} website")
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { step = 1 }) { Text("Back") }
                    Button(onClick = { step = 3 }, modifier = Modifier.weight(1f)) { Text("I copied my key →") }
                }
            }
            3 -> {
                Text("Paste your ${choice.provider.title.substringBefore(" (")} key", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(choice.keyWhere, style = MaterialTheme.typography.bodySmall, color = muted)
                for (f in choice.provider.fields) {
                    OutlinedTextField(
                        value = values[f.key] ?: "",
                        onValueChange = { fill(f.key, it.trim()); result = null; note = null },
                        label = { Text(f.label + if (f.optional) " (optional)" else "") },
                        placeholder = { Text(f.default.ifBlank { f.hint }) },
                        supportingText = { Text(f.hint) },
                        singleLine = true,
                        visualTransformation = if (f.secret) PasswordVisualTransformation() else VisualTransformation.None,
                        keyboardOptions = KeyboardOptions(keyboardType = if (f.secret) KeyboardType.Password else KeyboardType.Uri),
                        trailingIcon = {
                            TextButton(onClick = {
                                val pasted = clipboard.getText()?.text?.trim().orEmpty()
                                if (pasted.isNotEmpty()) {
                                    fill(f.key, pasted)
                                    result = null
                                    note = null
                                }
                            }) { Text("Paste") }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                note?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
                // Single primary button: tests live connection AND saves automatically on success!
                Button(
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        val c = credentials()
                        val missing = c.missing()
                        if (missing != null) {
                            note = "Paste your ${missing.label.lowercase(java.util.Locale.UK)} first."
                            return@Button
                        }
                        busy = true; result = null; note = null
                        scope.launch {
                            val check = GoldConnectionTest.run(GoldSources.create(c.provider), c, contract)
                            result = check
                            if (check is GoldConnectionTest.Result.Ok) {
                                val savedOk = withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).save(c) }.isSuccess }
                                if (savedOk) {
                                    settings.save(GoldPrefs(route = GoldRoute.OWN, provider = choice.provider, root = settings.load().root))
                                    GoldOrderFlow.changed()
                                    step = 4
                                } else {
                                    note = "Connection worked, but this phone could not encrypt the key."
                                }
                            }
                            busy = false
                        }
                    },
                ) { Text(if (busy) "Checking live feed…" else "Test & Activate Live Feed") }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    TextButton(onClick = { step = 2 }) { Text("Back") }
                    TextButton(
                        enabled = !busy,
                        onClick = {
                            val c = credentials()
                            val missing = c.missing()
                            if (missing != null) {
                                note = "Paste your ${missing.label.lowercase(java.util.Locale.UK)} first."
                            } else scope.launch {
                                busy = true
                                val ok = withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).save(c) }.isSuccess }
                                if (ok) {
                                    settings.save(GoldPrefs(route = GoldRoute.OWN, provider = choice.provider, root = settings.load().root))
                                    GoldOrderFlow.changed()
                                    step = 4
                                } else note = "Could not encrypt key on this phone."
                                busy = false
                            }
                        },
                    ) { Text("Save anyway (market closed)") }
                }
                result?.let { r ->
                    val closed = if (r is GoldConnectionTest.Result.Ok) null else GoldDataGuide.closedNote(Instant.now(), market)
                    Text(
                        r.words + (closed?.let { " $it" } ?: ""),
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (r is GoldConnectionTest.Result.Ok) MaterialTheme.colorScheme.onSurface else WarnAmber,
                    )
                    if (r is GoldConnectionTest.Result.Failed) {
                        Text(
                            "Tip: double-check for missing characters, or wait a minute if you just activated live CME data. If markets are closed (weekend), tap \"Save anyway\" above.",
                            style = MaterialTheme.typography.bodySmall, color = muted,
                        )
                    }
                }
            }
            else -> {
                val live = result is GoldConnectionTest.Result.Ok
                Text(
                    if (live) "● Live $name Order Flow Active" else "Key saved, not tested yet",
                    style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold,
                    color = if (live) com.golddesk.mobile.ui.ProfitGreen else WarnAmber,
                )
                Text(
                    if (!live) "Your key is encrypted on this phone. Your $name chart connects with it when ${market.exchange} is open, and says so if the provider refuses it."
                    else "Your ${choice.provider.title.substringBefore(" (")} key is encrypted on this phone. Your $name chart will now stream live footprints, order book depth, and buyer/seller volume (auto-aligned to your broker's $name price).",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    "Contract rollover is handled automatically (${contract.words}). You can remove your key or cancel with the provider anytime.",
                    style = MaterialTheme.typography.bodySmall, color = muted,
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = onDone, modifier = Modifier.weight(1f)) { Text("Open $name Chart") }
                    OutlinedButton(onClick = {
                        scope.launch {
                            withContext(Dispatchers.Default) { runCatching { GoldOrderFlow.vault(context).clear(choice.provider) } }
                            values.clear()
                            GoldOrderFlow.changed()
                            step = 3
                            note = "Removed your ${choice.provider.title} key from this phone."
                        }
                    }) { Text("Remove key") }
                }
            }
        }
        if (step != 4) TextButton(onClick = onAdvanced) { Text("Advanced settings (contract / manual provider)") }
    }
}

@Composable
private fun ChoiceCard(tag: String, s: GoldSignup, selected: Boolean, onSelect: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Card(Modifier.fillMaxWidth().clickable(onClick = onSelect)) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text((if (selected) "✓ " else "") + tag + ": " + s.provider.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            Text("Pick: " + s.plan, style = MaterialTheme.typography.bodySmall)
            Text(s.why, style = MaterialTheme.typography.bodySmall, color = muted)
            Text(s.price, style = MaterialTheme.typography.bodySmall, color = muted)
        }
    }
}
