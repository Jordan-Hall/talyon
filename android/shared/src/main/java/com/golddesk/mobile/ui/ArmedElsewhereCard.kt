package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.hub.AccountLease
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The accounts this member's other devices trade now. Nothing is drawn when there are none. */
@Composable
fun ArmedElsewhereCard(hub: HubSession, shown: Boolean, onInfo: (String) -> Unit, onError: (Throwable) -> Unit) {
    val context = LocalContext.current
    val device = remember { Prefs(context).phoneEngineId }
    val scope = rememberCoroutineScope()
    var armed by remember(hub) { mutableStateOf(emptyList<AccountLease.Armed>()) }
    suspend fun load() {
        try {
            val id = java.net.URLEncoder.encode(device, "UTF-8")
            AccountLease.armedList(hub.client.send("/v1/me/account-leases?device_id=$id"))?.let { all -> armed = all.filterNot { it.mine } }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }
    LaunchedEffect(hub, shown) {
        while (shown) {
            load()
            delay(if (armed.any { it.disarming }) 3_000 else 15_000)
        }
    }
    if (armed.isEmpty()) return
    SectionCard(title = "Trading on your other devices", icon = Icons.Filled.Lock, modifier = Modifier.fillMaxWidth().testTag("armed-elsewhere")) {
        for (a in armed) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.m), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("${a.account.login}", style = MaterialTheme.typography.titleSmall)
                Text(
                    if (a.disarming) "Waiting for ${a.where} to disarm" else "Armed on ${a.where}",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            OutlinedButton(
                enabled = !a.disarming,
                onClick = {
                    scope.launch {
                        try {
                            hub.client.send("/v1/me/account-lease/disarm", "POST", buildJsonObject { put("login", a.account.login); put("server", a.account.server) })
                            onInfo("Asked ${a.where} to disarm ${a.account.login}. Stops at the broker still hold.")
                            load()
                        } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) }
                    }
                },
            ) { Text(if (a.disarming) "Disarming…" else "Disarm") }
        }
        if (armed.any { it.disarming }) Text(
            "If it does not disarm within two minutes, that device is offline or needs the latest app.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
