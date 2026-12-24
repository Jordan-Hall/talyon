package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.AccountLease
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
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
import com.golddesk.mobile.data.Accounts
import com.golddesk.mobile.data.ArmAck
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import kotlinx.coroutines.launch
import kotlinx.coroutines.CoroutineScope

/**
 * Arm and Disarm, wherever they are offered: the Accounts page and the
 * Accounts sheet share this one control, so the checks before arming are the
 * same in both. Arming opens [ArmDialog]; disarming acts at once.
 *
 * [scope] outlives the page or sheet it is drawn in: closing it must not cut
 * an arm in half between the hub's lock and the engine.
 */
@Composable
internal fun ArmControl(
    session: CoreSession?,
    prefs: Prefs,
    scope: CoroutineScope,
    confirmIdentity: (String, () -> Unit) -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val engine = session?.state?.engine
    val connected = session?.connected == true
    var asking by remember { mutableStateOf(false) }
    if (engine?.armed == true) {
        OutlinedButton(
            onClick = { scope.launch { runCatching { session.client.disarm() }.onSuccess { session.refresh(); onInfo("Disarmed. Nothing trades on its own.") }.onFailure(onError) } },
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("disarm"),
            border = androidx.compose.foundation.BorderStroke(2.dp, MaterialTheme.colorScheme.onSurface),
        ) { Text("Disarm", style = MaterialTheme.typography.titleSmall) }
    } else if (engine?.findOnly != true) {
        // Never arm an account other than the one chosen: the engine can still be on the
        // previous one for a moment after a switch (29 Nov).
        val chosenLogin = prefs.activeAccount?.mtLogin ?: 0L
        val engineLogin = session?.state?.login ?: 0L
        val wrongAccount = ArmWords.wrongAccount(chosenLogin, engineLogin)
        val brokerUp = engine?.transportUp == true
        val brokerError = if (brokerUp) null else (engine?.brokerError ?: session?.brokerMessage)?.let(ArmWords::cleanBrokerError)?.takeIf { it.isNotEmpty() }
        if (wrongAccount) Hint("This phone is still connected to $engineLogin, not the account you chose. Log in to it again in the MT5 accounts list on the Accounts page before arming.")
        else if (connected && brokerError != null) Text(
            "Cannot arm: ${brokerError.trimEnd('.')}. Use Log in again to check the account number, password or server.",
            color = LossRed,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(bottom = 8.dp),
        )
        Button(onClick = { asking = true }, enabled = connected && !wrongAccount && brokerError == null, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("arm"), colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary)) { Text("Arm the engine…", style = MaterialTheme.typography.titleSmall) }
    }
    if (asking && session != null) ArmDialog(session, prefs, scope, confirmIdentity, onError, onInfo) { asking = false }
}

/** The question before arming: which account, whether it is real money, and a tick that it was read, every time. */
@Composable
internal fun ArmDialog(
    session: CoreSession,
    prefs: Prefs,
    scope: CoroutineScope,
    confirmIdentity: (String, () -> Unit) -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val leaseContext = LocalContext.current.applicationContext
    var read by remember { mutableStateOf(false) }
    val acct = session.state
    // Several accounts at once: the confirmation names this account and every other one already armed.
    val accountsRunning by com.golddesk.mobile.engine.EngineService.accountsRunning.collectAsState()
    val armingName = prefs.activeAccount?.name?.takeIf { it.isNotBlank() }
    val othersArmed = com.golddesk.mobile.engine.SeveralAccounts.armed(accountsRunning, exceptKey = prefs.activeAccount?.storageKey)
    val severalOn = accountsRunning.isNotEmpty() && armingName != null
    // The broker reports the mode; only demo/contest/sim skip the real-money tick.
    // Until it has answered, the dialog names the saved account and Arm stays off.
    val saved = prefs.activeAccount
    val brokerError = if (acct?.engine?.transportUp == true) null else (acct?.engine?.brokerError ?: session.brokerMessage)
    val who = ArmWords.identity(acct?.login, acct?.server, acct?.accountMode, saved?.mtLogin ?: 0, saved?.mtServer.orEmpty(), brokerError = brokerError)
    val looksReal = who.real
    val tickReal = looksReal && !who.connecting
    val accent = if (who.failed != null) LossRed else if (who.connecting) MaterialTheme.colorScheme.onSurfaceVariant else if (looksReal) LossRed else ProfitGreen
    val badgeText = when {
        who.failed != null -> "▲ Login failed"
        who.connecting -> "● Connecting"
        looksReal -> "▲ Real money"
        else -> "● Demo"
    }
    Dialog(
        onDismissRequest = onDismiss,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false),
    ) {
        androidx.compose.material3.Surface(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp, vertical = 24.dp),
            shape = androidx.compose.foundation.shape.RoundedCornerShape(22.dp),
            color = MaterialTheme.colorScheme.surface,
            tonalElevation = 6.dp,
            border = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.35f)),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                // Header
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        if (severalOn) com.golddesk.mobile.engine.SeveralAccounts.armTitle(armingName!!) else "Arm the engine?",
                        style = MaterialTheme.typography.headlineSmall,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    Text(
                        if (severalOn) com.golddesk.mobile.engine.SeveralAccounts.armDetail(armingName!!, othersArmed) else "Live order management turns on for this device.",
                        modifier = Modifier.testTag("arm-detail"),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }

                // Account Identity Card
                androidx.compose.material3.Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = androidx.compose.foundation.shape.RoundedCornerShape(14.dp),
                    color = accent.copy(alpha = 0.10f),
                    border = androidx.compose.foundation.BorderStroke(1.dp, accent.copy(alpha = 0.35f)),
                ) {
                    Column(
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        androidx.compose.material3.Surface(
                            shape = androidx.compose.foundation.shape.RoundedCornerShape(999.dp),
                            color = accent.copy(alpha = 0.18f),
                        ) {
                            Text(
                                badgeText,
                                style = MaterialTheme.typography.labelSmall,
                                color = accent,
                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
                            )
                        }
                        Text(
                            who.line,
                            style = MaterialTheme.typography.titleSmall,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                        if (who.failed != null) {
                            Text(
                                "${who.failed.trimEnd('.')}. Close this and use Log in again to check the account number, password or server.",
                                style = MaterialTheme.typography.bodySmall,
                                color = LossRed,
                            )
                        } else if (who.connecting) {
                            Text(
                                "Arm turns on as soon as your broker answers. You can leave this open.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }

                // Concise scannable checklist (replaces dense 11-line wall of text)
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf(
                        "Places and updates your orders, breakeven, trailing stops, and layering automatically.",
                        "Single-device lock: if this account is armed on another device, this one says so and does not arm.",
                        "Verify the account number and broker server above belong to you.",
                    ).forEach { point ->
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalAlignment = Alignment.Top,
                        ) {
                            Text(
                                "•",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.primary,
                            )
                            Text(
                                point,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.weight(1f),
                            )
                        }
                    }
                }

                // Unclipped confirmation checkbox card
                androidx.compose.material3.Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = androidx.compose.foundation.shape.RoundedCornerShape(14.dp),
                    color = if (read) MaterialTheme.colorScheme.primary.copy(alpha = 0.12f) else MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.45f),
                    border = androidx.compose.foundation.BorderStroke(
                        1.dp,
                        if (read) MaterialTheme.colorScheme.primary.copy(alpha = 0.6f) else MaterialTheme.colorScheme.outline.copy(alpha = 0.25f),
                    ),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .toggleable(
                                value = read,
                                role = androidx.compose.ui.semantics.Role.Checkbox,
                                onValueChange = { read = it },
                            )
                            .padding(horizontal = 12.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Checkbox(checked = read, onCheckedChange = null)
                        Text(
                            ArmWords.tick(tickReal),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurface,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }

                // Balanced side-by-side actions
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    OutlinedButton(
                        onClick = onDismiss,
                        modifier = Modifier.weight(1f).heightIn(min = MinTap),
                    ) {
                        Text("Cancel")
                    }
                    Button(
                        onClick = {
                            onDismiss()
                            val arm = {
                                scope.launch {
                                    // The hub's lease first: armed on another device, this one does not arm.
                                    val ownEngine = prefs.engineMode == "phone"
                                    val account = AccountLease.Account(acct?.login ?: 0, acct?.server.orEmpty())
                                    val hub = AccountLease.SignedInHub(leaseContext, prefs.phoneEngineId)
                                    when (val go = AccountLease.checkBeforeArm(hub, account, ownEngine)) {
                                        is AccountLease.ArmDecision.Refuse -> onInfo(go.message)
                                        is AccountLease.ArmDecision.Arm ->
                                            runCatching { session.client.arm(ArmAck(warningRead = read, realAccount = read && looksReal)) }
                                                .onSuccess { session.refresh(); onInfo(AccountLease.armedWords(go.warning)) }
                                                .onFailure {
                                                    // Not armed after all: the account is free for another device.
                                                    if (ownEngine && account.known) runCatching { hub.release(account) }
                                                    onError(it)
                                                }
                                    }
                                }
                                Unit
                            }
                            if (prefs.requireBiometricToArm) confirmIdentity("Arm this account", arm) else arm()
                        },
                        enabled = !who.connecting && read,
                        modifier = Modifier.weight(1.3f).heightIn(min = MinTap),
                    ) {
                        Text("Arm engine", maxLines = 1)
                    }
                }
            }
        }
    }
}
