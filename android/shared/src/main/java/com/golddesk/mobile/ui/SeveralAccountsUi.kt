package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.engine.SeveralAccounts

/**
 * Home, while several accounts run at once: every account's engine with
 * whether it is armed, its own Disarm, and one Disarm all. An account that
 * is armed is never off this card.
 */
@Composable
internal fun SeveralAccountsCard(
    running: List<SeveralAccounts.Running>,
    onDisarm: (SeveralAccounts.Running) -> Unit,
    onDisarmAll: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val armed = SeveralAccounts.armed(running)
    Surface(
        Modifier.fillMaxWidth().testTag("several-accounts"), shape = RoundedCornerShape(Radius.card), color = scheme.surface,
        border = BorderStroke(1.dp, if (armed.isNotEmpty()) scheme.primary.copy(alpha = 0.6f) else scheme.outline),
    ) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(SeveralAccounts.notificationTitle(running), style = MaterialTheme.typography.titleMedium, modifier = Modifier.testTag("several-accounts-title"))
            for (r in running.sortedByDescending { it.armed }) {
                Row(Modifier.fillMaxWidth().heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(r.name + if (r.onScreen) " (on screen)" else "", style = MaterialTheme.typography.bodyLarge)
                        val brokerFailed = !r.brokerUp && !r.error.isNullOrBlank()
                        Text(
                            SeveralAccounts.line(r).removePrefix("${r.name} · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = when { r.wrongAccount || brokerFailed -> LossRed; r.armed -> scheme.primary; else -> scheme.onSurfaceVariant },
                            modifier = Modifier.testTag("several-account-${r.accountId}"),
                        )
                        if (brokerFailed) {
                            Text(
                                SeveralAccounts.cleanError(r.error!!),
                                style = MaterialTheme.typography.bodySmall,
                                color = LossRed,
                            )
                        }
                    }
                    if (r.armed) OutlinedButton(onClick = { onDisarm(r) }, modifier = Modifier.heightIn(min = MinTap).testTag("several-disarm-${r.accountId}")) { Text("Disarm") }
                }
            }
            if (armed.isNotEmpty()) OutlinedButton(
                onClick = onDisarmAll, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("several-disarm-all"),
                border = BorderStroke(2.dp, scheme.onSurface),
            ) { Text(if (armed.size == 1) "Disarm ${armed[0].name}" else "Disarm all ${armed.size}") }
        }
    }
}

/**
 * Settings, Account: "Run several accounts at once" and, with it on, Keep
 * running for each saved account. Changing the setting stops every engine and
 * starts again the other way, which disarms whatever is armed: it asks first
 * and names those accounts.
 */
@Composable
internal fun ColumnScope.SeveralAccountsSetting(prefs: Prefs, session: CoreSession?, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    var on by remember { mutableStateOf(prefs.runSeveralAccounts) }
    var keep by remember { mutableStateOf(prefs.keepRunningIds) }
    var asking by remember { mutableStateOf<Boolean?>(null) }
    val running by EngineService.accountsRunning.collectAsState()
    val onScreen = prefs.activeAccount
    // What is armed now, whichever way accounts run: with the setting off, the one engine on screen.
    val armedNow = if (running.isNotEmpty()) SeveralAccounts.armed(SeveralAccounts.withScreen(running, onScreen?.storageKey, session?.state?.engine?.armed, session?.state?.login ?: 0L))
        else if (session?.state?.engine?.armed == true && onScreen != null) listOf(SeveralAccounts.Running(onScreen.storageKey, onScreen.id, onScreen.name, armed = true))
        else emptyList()

    fun change(value: Boolean) {
        prefs.runSeveralAccounts = value
        on = value
        if (prefs.engineMode == "phone" && prefs.isCoreConfigured) EngineService.start(context)
        onInfo(SeveralAccounts.settingChangeWords(value, armedNow))
    }

    Box(Modifier.testTag("settings-several-accounts")) {
        ToggleRow(
            "Run several accounts at once",
            "Off: one account is connected, and switching disarms the one you leave. On: accounts with Keep running stay connected when you look at another, each armed or not on its own. Up to ${SeveralAccounts.CAP} at once.",
            on,
        ) { value -> if (armedNow.isEmpty()) change(value) else asking = value }
    }
    if (on) {
        val accounts = prefs.accounts.filter(SeveralAccounts::eligible)
        Hint("The account on screen is always connected. Each account keeps its own connection, settings, limits and arm. Each follows ${com.golddesk.mobile.BuildConfig.BRAND_NAME} signals by its own channel settings. Alerts are for the account on screen.")
        for (account in accounts) {
            Box(Modifier.testTag("keep-running-${account.id}")) {
                ToggleRow(
                    "Keep ${account.name} running",
                    com.golddesk.mobile.data.Accounts.detail(account) + (SeveralAccounts.pickerWords(running, account)?.let { " · $it" } ?: ""),
                    account.id in keep,
                ) { value ->
                    val refusal = if (value) SeveralAccounts.keepRunningRefusal(prefs.accounts, onScreen, keep, account.id) else null
                    if (refusal != null) onInfo(refusal)
                    else {
                        val wasArmed = running.any { it.key == account.storageKey && it.armed } && account.id != onScreen?.id
                        keep = if (value) keep + account.id else keep - account.id
                        prefs.keepRunningIds = keep
                        if (prefs.engineMode == "phone" && prefs.isCoreConfigured) EngineService.start(context)
                        onInfo(when {
                            value -> "${account.name} stays connected when another account is on screen."
                            account.id == onScreen?.id -> "${account.name} is on screen, so it stays connected for now."
                            wasArmed -> "${account.name} is stopped and disarmed."
                            else -> "${account.name} is stopped."
                        })
                    }
                }
            }
        }
    }

    asking?.let { value ->
        AlertDialog(
            onDismissRequest = { asking = null },
            title = { Text(if (value) "Run several accounts at once?" else "Back to one account at a time?") },
            text = { Text(SeveralAccounts.settingChangeWords(value, armedNow)) },
            confirmButton = {
                TextButton(onClick = { asking = null; change(value) }, modifier = Modifier.heightIn(min = MinTap).testTag("several-accounts-confirm")) {
                    Text("Disarm ${SeveralAccounts.names(armedNow)} and change")
                }
            },
            dismissButton = { TextButton(onClick = { asking = null }, modifier = Modifier.heightIn(min = MinTap)) { Text("Leave it as it is") } },
        )
    }
}
