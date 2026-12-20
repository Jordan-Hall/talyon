package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import com.golddesk.mobile.trading.TradeMath
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** Engine-backed selection, not a local preference or an automatic strategy-disable rule. */
@Composable
fun LowAccountOverrideCard(session: CoreSession) {
    val scope = rememberCoroutineScope()
    val account = session.state?.let { MobileAccount.from(it) }
    var settings by remember(account) { mutableStateOf<LowAccountOverrides?>(null) }
    var error by remember(account) { mutableStateOf<String?>(null) }
    var busy by remember(account) { mutableStateOf(false) }
    var confirmation by remember(account) { mutableStateOf<LowAccountStrategy?>(null) }
    suspend fun refresh() {
        try {
            val next = session.client.lowAccountOverrides()
            if (next.account == account) { settings = next; error = null }
            else { settings = null; error = "Account changed. Refresh before editing." }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            error = if (e is CoreError && e.code == 404) "Update the desk to use Low account override." else "Cannot read override settings: ${e.message}"
        }
    }
    LaunchedEffect(account, session.connected) {
        while (isActive) { if (!busy) refresh(); com.golddesk.mobile.engine.visibleDelay(10_000) }
    }
    fun save(strategy: LowAccountStrategy, enabled: Boolean) {
        if (busy || account == null) return
        busy = true
        scope.launch {
            try {
                val request = buildJsonObject {
                    put("account", account.json()); put("strategy_id", strategy.id)
                    put("enabled", enabled); put("expected_enabled", strategy.enabled); put("acknowledge", enabled)
                }
                val next = session.client.setLowAccountOverride(request)
                if (next.account == account) { settings = next; error = null }
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { error = "Save not confirmed. Refresh to check the stored selection: ${e.message}" }
            finally { busy = false }
        }
    }
    OutlinedCard(shape = RoundedCornerShape(20.dp), modifier = Modifier.fillMaxWidth().testTag("low-account-override")) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Low account override", style = MaterialTheme.typography.titleLarge)
            Text("Keep minimum-lot entries eligible below the selected account threshold. This does not switch strategies off.",
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            settings?.strategies?.forEach { strategy ->
                val matchingCurrency = account?.currency == strategy.currency
                val eligible = matchingCurrency && (session.state?.equity ?: 0.0).let { it > 0 && it < strategy.thresholdCash }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f)) {
                        Text(strategy.name, style = MaterialTheme.typography.titleSmall)
                        Text("Below ${Money.format(strategy.thresholdCash, strategy.currency)}", style = MaterialTheme.typography.bodySmall)
                        val status = when {
                            !strategy.enabled -> "Override off · normal sizing applies"
                            !strategy.strategyEnabled -> "Override saved · strategy is currently paused"
                            !matchingCurrency -> "Override saved · account currency does not match"
                            !eligible -> "Override stays on · normal sizing at this equity"
                            else -> "Active · minimum-lot risk may exceed the percentage cap"
                        }
                        Text(status, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Switch(checked = strategy.enabled, enabled = !busy && error == null,
                        modifier = Modifier.semantics { contentDescription = "Low account override for ${strategy.name}" },
                        onCheckedChange = { enabled -> if (enabled) confirmation = strategy else save(strategy, false) })
                }
            }
            if (settings?.strategies?.isEmpty() == true) Text("No deterministic strategies are configured. Add a native profile before selecting an override.", style = MaterialTheme.typography.bodySmall)
            if (busy || settings == null && error == null) LinearProgressIndicator(Modifier.fillMaxWidth())
            error?.let { message ->
                Text(message, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { scope.launch { refresh() } }, enabled = !busy) { Text("Refresh settings") }
            }
        }
    }
    confirmation?.let { strategy ->
        AlertDialog(onDismissRequest = { confirmation = null },
            title = { Text("Enable Low account override?") },
            text = { Text("For ${strategy.name}, a broker-minimum lot below ${Money.format(strategy.thresholdCash, strategy.currency)} may exceed target risk and the account percentage cap. The stop is preserved and the whole account can be lost. This does not arm the engine, enable a paused strategy, or bypass broker requirements.") },
            confirmButton = { Button(onClick = { confirmation = null; save(strategy, true) }) { Text("Enable override") } },
            dismissButton = { TextButton(onClick = { confirmation = null }) { Text("Keep off") } })
    }
}
