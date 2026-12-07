package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.AccountLease
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.foundation.clickable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.material3.Switch
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.AppRelease
import com.golddesk.mobile.data.Accounts
import com.golddesk.mobile.data.ArmAck
import com.golddesk.mobile.data.BridgeApi
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.data.Updater
import kotlinx.coroutines.launch
import java.util.Locale

/**
 * The engine page: what the engine is connected to, whether it is armed, and
 * where it runs. Arming is the one action in the app that lets money move on
 * its own, so it is the page's single bold control and sits behind a warning
 * that has to be read every time.
 */
@Composable
fun EngineScreen(
    session: CoreSession?,
    prefs: Prefs,
    phoneEngineRunning: Boolean,
    contentPadding: PaddingValues,
    onEngineConfigChanged: () -> Unit,
    onStartPhoneEngine: () -> Unit,
    onStopPhoneEngine: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    /**
     * Runs its argument only after the owner proves who they are. Arming is
     * the one action that lets money move on its own, and on a phone holding
     * broker credentials a lost handset would otherwise be enough.
     */
    confirmIdentity: (String, () -> Unit) -> Unit = { _, run -> run() },
    onSignIn: (() -> Unit)? = null,
) {
    val scope = rememberCoroutineScope()
    val leaseContext = LocalContext.current.applicationContext
    var armDialog by remember { mutableStateOf(false) }
    // The unconfirmed-command ids, folded away unless asked for.
    var uncertainOpen by remember { mutableStateOf(false) }
    val state = session?.state
    val engine = state?.engine
    val connected = session?.connected == true
    val armed = engine?.armed == true
    val desk = prefs.builtInDeskName

    Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 16.dp)) {
        // ---- armed: the page's one bold statement ----------------------------------
        Gap(10)
        ArmedPanel(
            armed = armed,
            detail = when {
                session == null -> "No MT5 account yet. Connect an MT5 account below."
                engine?.findOnly == true -> "This desk reads the channels and never trades. Your phone trades your own MT5 account: add it under MT5 accounts, then arm it there."
                !connected -> "The account is not answering, so it cannot be armed. Check the connection below, then try again."
                armed -> "The desk is trading this account: your orders, breakeven, trailing, take-profit steps and signals set to Auto all act on their own."
                engine?.lease != null -> "Another device (${engine.lease.engineId}) holds this account. Disarm it there first."
                else -> "Nothing trades on its own. Stops and targets already at the broker still hold."
            },
        )

        // ---- health: one row per link in the chain --------------------------------
        SectionTitle("Connection")
        val where = if (prefs.engineMode == "phone") "on this phone" else if (prefs.hasBuiltInDesk) "on $desk" else "remote"
        HealthRow(
            if (session == null) Tone.ALARM else if (connected) Tone.OK else Tone.ALARM,
            "Connection", when { session == null -> "not set up"; connected -> "running $where"; else -> "not answering" },
            if (!connected) session?.lastError else null,
        )
        if (state != null) {
            val up = engine?.transportUp == true
            val downDetail = engine?.brokerError ?: session?.brokerMessage
            HealthRow(
                if (up) Tone.OK else Tone.ALARM,
                "Broker link",
                if (up) "up · ${engine?.staleMs ?: 0} ms" else "down: orders cannot reach MT5",
                if (!up) downDetail else null,
            )
            val saved = prefs.activeAccount
            val who = ArmWords.identity(state.login, state.server, state.accountMode, saved?.mtLogin ?: 0, saved?.mtServer.orEmpty())
            HealthRow(
                if (who.connecting) Tone.CAUTION else if (who.real) Tone.CAUTION else Tone.OK, "Account",
                if (who.connecting) who.line else "${state.login} · ${state.server} · " + ArmWords.modeWords(state.accountMode).replaceFirstChar { it.lowercase() },
            )
            HealthRow(Tone.OK, "Balance", com.golddesk.mobile.data.Money.format(state.balance, state.currency), mark = false)
            HealthRow(Tone.OK, "Equity", com.golddesk.mobile.data.Money.format(state.equity, state.currency), mark = false)
        }
        // Commands the broker has not confirmed. What matters is how many and
        // of what kind -- the mutation ids are for a log, not for someone
        // glancing at this while a trade is moving. Tap to see them.
        if (!engine?.uncertain.isNullOrEmpty()) {
            val ids = engine!!.uncertain
            val kinds = ids.groupingBy { id ->
                when {
                    "-trail-" in id -> "stop move"
                    "-close-" in id -> "close"
                    "-cancel-" in id -> "cancel"
                    else -> "order"
                }
            }.eachCount()
            val summary = kinds.entries.joinToString(", ") { (kind, n) ->
                "$n $kind" + if (n == 1) "" else "s"
            }
            Gap(4)
            Text(
                "Waiting on the broker: $summary",
                color = WarnAmber,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.clickable { uncertainOpen = !uncertainOpen },
            )
            if (uncertainOpen) {
                for (id in ids) {
                    Text(id, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
        Gap(14)
        if (armed) {
            OutlinedButton(
                onClick = { scope.launch { runCatching { session!!.client.disarm() }.onSuccess { session.refresh(); onInfo("Disarmed. Nothing trades on its own.") }.onFailure(onError) } },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                border = androidx.compose.foundation.BorderStroke(2.dp, MaterialTheme.colorScheme.onSurface),
            ) { Text("Disarm", style = MaterialTheme.typography.titleSmall) }
        } else if (engine?.findOnly != true) {
            // Never arm an account other than the one chosen: the engine can still be on the
            // previous one for a moment after a switch (29 Nov).
            val chosenLogin = prefs.activeAccount?.mtLogin ?: 0L
            val engineLogin = session?.state?.login ?: 0L
            val wrongAccount = chosenLogin > 0 && engineLogin > 0 && chosenLogin != engineLogin
            if (wrongAccount) Hint("This phone is still connected to $engineLogin, not the account you chose. Log in to it again in the MT5 accounts list on this screen before arming.")
            Button(onClick = { armDialog = true }, enabled = connected && !wrongAccount, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary)) { Text("Arm the engine…", style = MaterialTheme.typography.titleSmall) }
        }

        if (prefs.engineMode == "phone") {
            SectionTitle("Running on this phone")
            Hint(
                if (phoneEngineRunning && prefs.runSeveralAccounts) "Running in the background. Stop ends all watching and trading from this phone, for every account running on it, and disarms them all."
                else if (phoneEngineRunning) "Running in the background, so fills, stops and signals are watched with the app shut. Stop ends all watching and trading from this phone."
                else "Stopped: nothing on this phone is watching the account.",
            )
            Gap(6)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = onStartPhoneEngine, enabled = !phoneEngineRunning, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Start on this phone") }
                OutlinedButton(onClick = onStopPhoneEngine, enabled = phoneEngineRunning, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Stop on this phone") }
            }
        }
        if (prefs.engineMode != "phone" && session != null) DeskConnectionSection(session, onInfo, onError)
        ConnectionsPanel(prefs, session, onEngineConfigChanged, onSignIn = onSignIn)
    }

    if (armDialog && session != null) {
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
        val who = ArmWords.identity(acct?.login, acct?.server, acct?.accountMode, saved?.mtLogin ?: 0, saved?.mtServer.orEmpty())
        val looksReal = who.real
        val tickReal = looksReal && !who.connecting
        val accent = if (who.connecting) MaterialTheme.colorScheme.onSurfaceVariant else if (looksReal) LossRed else ProfitGreen
        val badgeText = when {
            who.connecting -> "● Connecting"
            looksReal -> "▲ Real money"
            else -> "● Demo"
        }
        androidx.compose.ui.window.Dialog(
            onDismissRequest = { armDialog = false },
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
                            if (who.connecting) {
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
                            onClick = { armDialog = false },
                            modifier = Modifier.weight(1f).heightIn(min = MinTap),
                        ) {
                            Text("Cancel")
                        }
                        Button(
                            onClick = {
                                armDialog = false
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
}


/**
 * Armed or not, said so it cannot be missed: armed is a filled accent panel
 * with a solid mark, disarmed an outlined one with a hollow mark, and the
 * word itself is the largest type on the page.
 */
@Composable
internal fun ArmedPanel(armed: Boolean, detail: String) {
    val scheme = MaterialTheme.colorScheme
    val bg = if (armed) scheme.primary else scheme.surface
    val fg = if (armed) scheme.onPrimary else scheme.onSurface
    androidx.compose.material3.Surface(
        Modifier.fillMaxWidth(), shape = androidx.compose.foundation.shape.RoundedCornerShape(Radius.card), color = bg,
        border = if (armed) null else androidx.compose.foundation.BorderStroke(1.dp, scheme.outline),
    ) {
        Row(Modifier.padding(Space.l), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.l)) {
            // Filled disc when live, a ring when not: the state in shape.
            androidx.compose.foundation.Canvas(Modifier.size(28.dp)) {
                if (armed) drawCircle(fg) else drawCircle(fg, style = androidx.compose.ui.graphics.drawscope.Stroke(3.dp.toPx()))
            }
            Column(Modifier.weight(1f)) {
                Text(if (armed) "Armed" else "Disarmed", style = MaterialTheme.typography.headlineMedium, color = fg)
                Text(detail, style = MaterialTheme.typography.bodyMedium, color = fg.copy(alpha = 0.85f))
            }
        }
    }
}

/** One link in the chain from phone to broker: its state by shape, its name, what it is doing. */
@Composable
private fun HealthRow(tone: Tone, label: String, value: String, detail: String? = null, mark: Boolean = true) {
    val c = when (tone) { Tone.OK -> MaterialTheme.colorScheme.onSurfaceVariant; Tone.CAUTION -> WarnAmber; Tone.ALARM -> Tone.ALARM.colors().second }
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
        if (mark) ToneMark(tone, c, 14.dp) else androidx.compose.foundation.layout.Spacer(Modifier.size(14.dp))
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.width(96.dp))
        Column(Modifier.weight(1f)) {
            Text(value, style = MaterialTheme.typography.bodyMedium, color = if (tone == Tone.OK) MaterialTheme.colorScheme.onSurface else c)
            detail?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        }
    }
}

@Composable
internal fun ToggleRow(title: String, hint: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().padding(top = 6.dp)) {
        androidx.compose.foundation.layout.Column(Modifier.weight(1f)) {
            androidx.compose.material3.Text(title, style = androidx.compose.material3.MaterialTheme.typography.bodyLarge)
            Hint(hint)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
