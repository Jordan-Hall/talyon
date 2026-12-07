package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import android.content.Context
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.*
import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.launch

/** One segmented choice between connection modes, with what the selected one needs underneath. */
@Composable
internal fun ConnectionModeSelector(modes: List<ConnectionMode>, selected: ConnectionMode, enabled: Boolean = true, onSelect: (ConnectionMode) -> Unit) {
    val haptic = rememberHaptic()
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        modes.forEachIndexed { index, mode ->
            SegmentedButton(
                selected = mode == selected,
                enabled = enabled,
                onClick = { if (mode != selected) { haptic(Haptic.Tick); onSelect(mode) } },
                shape = SegmentedButtonDefaults.itemShape(index, modes.size),
                modifier = Modifier.heightIn(min = MinTap),
            ) { Text(mode.short, maxLines = 2, textAlign = androidx.compose.ui.text.style.TextAlign.Center) }
        }
    }
}

/**
 * MT5 accounts the way MT5 lays them out: the account in use on top with
 * whether it is connected and a way to log in to it again, every other saved
 * account underneath (tap one to log in to it), and adding an account in its
 * own sheet. With nothing saved yet the adding form is the page.
 */
@Composable
internal fun ConnectionsPanel(
    prefs: Prefs,
    session: CoreSession?,
    onChanged: () -> Unit,
    onSignIn: (() -> Unit)? = null,
) {
    var accounts by remember { mutableStateOf(prefs.accounts) }
    var active by remember { mutableStateOf(prefs.activeAccountId) }
    val panelContext = LocalContext.current
    val runningAccounts by EngineService.accountsRunning.collectAsState()
    var adding by remember { mutableStateOf(false) }
    var switchingTo by remember { mutableStateOf<TradingAccount?>(null) }
    var switchBusy by remember { mutableStateOf(false) }
    var switchError by remember { mutableStateOf<String?>(null) }
    val switchScope = rememberCoroutineScope()
    var loggingIn by remember { mutableStateOf<TradingAccount?>(null) }
    var removing by remember { mutableStateOf<TradingAccount?>(null) }
    var naming by remember { mutableStateOf<TradingAccount?>(null) }
    // An account picked on the brand's page opens the form ready to finish.
    val fromHub by HubRuntime.pendingFromHub.collectAsState()
    LaunchedEffect(fromHub) { if (fromHub != null && accounts.isNotEmpty()) adding = true }
    fun refreshed(account: TradingAccount) { accounts = prefs.accounts; active = account.id; onChanged() }

    if (accounts.isEmpty()) {
        ConnectMt5Form(prefs, session, onConnected = ::refreshed, preset = fromHub, onSignIn = onSignIn)
        return
    }
    val current = accounts.firstOrNull { it.id == active && prefs.setupComplete }
    val engine by EngineService.state.collectAsState()
    if (current != null) {
        val status = accountStatus(
            connected = session?.connected == true, brokerUp = session?.state?.engine?.transportUp == true,
            balance = session?.state?.balance ?: 0.0, currency = session?.state?.currency.orEmpty(),
            brokerMessage = session?.state?.engine?.brokerError ?: session?.brokerMessage, sessionError = session?.lastError,
            engineError = engine.error, engineRunning = engine.running || session?.connected == true,
            expectedLogin = current.mtLogin, engineLogin = session?.state?.login ?: 0L,
        )
        CurrentAccountCard(current, status, onLogin = { loggingIn = current }, onNickname = { naming = current })
    }
    val others = accounts.filter { it.id != current?.id }
    if (others.isNotEmpty()) {
        SectionTitle(if (current != null) "Other accounts" else "Saved accounts")
        // UX #2: tapping another saved account switches directly without asking for the password again.
        for (account in others) AccountRow(account, status = com.golddesk.mobile.engine.SeveralAccounts.pickerWords(runningAccounts, account), onNickname = { naming = account }) {
            switchError = null
            switchingTo = account
        }
    }
    OutlinedButton(
        onClick = { adding = true }, shape = RoundedCornerShape(Radius.control),
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("add-account"),
    ) { Text("Add account") }
    if (others.isNotEmpty()) Hint(
        if (prefs.runSeveralAccounts && prefs.engineMode == "phone") "Several accounts run at once: an account with Keep running (Settings, Account) stays connected and keeps its arm when you log in to another. One without is stopped and disarmed. Check the login and server before arming."
        else "Logging in to another account disarms the one you leave. Check the login and server before arming the new one.")

    naming?.let { account ->
        NicknameDialog(account, onDismiss = { naming = null }) { typed ->
            prefs.accounts = com.golddesk.mobile.data.Accounts.rename(prefs.accounts, account.id, typed)
            naming = null
            accounts = prefs.accounts
            onChanged()
        }
    }

    switchingTo?.let { account ->
        AlertDialog(
            onDismissRequest = { if (!switchBusy) switchingTo = null },
            title = { Text("Switch to ${account.name}?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        if (prefs.runSeveralAccounts && prefs.engineMode == "phone") {
                            "Your active screen switches to ${account.name}. Any account with Keep running stays connected."
                        } else {
                            "Switching disarms ${current?.name ?: "the current account"} and connects ${account.name} without re-entering your password."
                        },
                    )
                    switchError?.let { Text(it, color = LossRed, style = MaterialTheme.typography.bodySmall) }
                    TextButton(
                        enabled = !switchBusy,
                        onClick = { switchingTo = null; loggingIn = account },
                    ) { Text("Log in with password or remove…") }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = !switchBusy,
                    onClick = {
                        switchBusy = true
                        switchError = null
                        switchScope.launch {
                            runCatching { switchToAccount(panelContext, prefs, session, account) }
                                .onSuccess {
                                    switchBusy = false
                                    switchingTo = null
                                    refreshed(account)
                                }
                                .onFailure { e ->
                                    switchBusy = false
                                    switchError = e.message ?: "Could not switch account"
                                }
                        }
                    },
                ) { Text(if (switchBusy) "Switching…" else "Switch account") }
            },
            dismissButton = {
                TextButton(enabled = !switchBusy, onClick = { switchingTo = null }) { Text("Cancel") }
            },
        )
    }

    loggingIn?.let { account ->
        LoginSheet(
            prefs, session, account, inUse = account.id == current?.id, leaving = current,
            onDismiss = { loggingIn = null },
            onLoggedIn = { loggingIn = null; refreshed(it) },
            onRemove = { loggingIn = null; removing = account },
        )
    }
    removing?.let { account ->
        RemoveConnectionSheet(account, onDismiss = { removing = null }) {
            accounts = accounts.filterNot { it.id == account.id }; prefs.accounts = accounts
            removing = null
            // Several accounts at once: a removed account's engine is stopped now, which disarms it.
            if (prefs.runSeveralAccounts) {
                prefs.keepRunningIds = prefs.keepRunningIds - account.id
                if (prefs.engineMode == "phone" && prefs.isCoreConfigured) EngineService.start(panelContext)
            }
        }
    }
    if (adding) AppSheet(onDismiss = { adding = false; HubRuntime.pendingFromHub.value = null }) {
        Text("Add account", style = MaterialTheme.typography.headlineSmall)
        ConnectMt5Form(
            prefs, session,
            onConnected = { adding = false; refreshed(it) },
            onCancel = { adding = false; HubRuntime.pendingFromHub.value = null },
            preset = fromHub,
            onSignIn = onSignIn?.let { fn -> { adding = false; fn() } },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppSheet(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).imePadding(),
            verticalArrangement = Arrangement.spacedBy(Space.m), content = content,
        )
    }
}

/** How the account in use is getting on, in the words the card shows. */
internal enum class Link { CONNECTED, CONNECTING, DOWN }
internal data class AccountStatus(val link: Link, val title: String, val detail: String)

/**
 * The account card's status. A broker that turned the login down says why,
 * and the way out is always the same button: log in again.
 */
internal fun accountStatus(
    connected: Boolean, brokerUp: Boolean, balance: Double, currency: String,
    brokerMessage: String?, sessionError: String?, engineError: String?, engineRunning: Boolean,
    expectedLogin: Long = 0, engineLogin: Long = 0,
): AccountStatus {
    val fix = "Log in again to re-enter the password, or check the login and server."
    return when {
        // The connection on this phone is on a different account from the one
        // this card names: never "Connected", and never another account's balance.
        connected && expectedLogin > 0 && engineLogin > 0 && expectedLogin != engineLogin -> AccountStatus(Link.DOWN, "Not on this account",
            "This phone is still connected to $engineLogin. Log in again to move it to this account. Do not arm until this card says Connected.")
        connected && brokerUp -> AccountStatus(Link.CONNECTED, "Connected",
            "Balance ${Money.format(balance, currency)}")
        !engineError.isNullOrBlank() -> AccountStatus(Link.DOWN, "Not connected", "$engineError. $fix")
        connected && !brokerMessage.isNullOrBlank() -> AccountStatus(Link.DOWN, "Broker login failed", "${brokerMessage.trimEnd('.')}. $fix")
        connected -> AccountStatus(Link.CONNECTING, "Logging in to the broker…", "This can take up to a minute.")
        !sessionError.isNullOrBlank() && !engineRunning -> AccountStatus(Link.DOWN, "Not connected", "${sessionError.trimEnd('.')}. $fix")
        engineRunning -> AccountStatus(Link.CONNECTING, "Connecting…", "Starting the connection on this phone.")
        else -> AccountStatus(Link.DOWN, "Not connected", "Log in to connect this account.")
    }
}

/** Where a saved connection points: the MT5 login and server, or just "Desk" (its address is never shown). */
private fun TradingAccount.where(): String =
    if (mtLogin > 0) "$mtLogin on $mtServer" else "desk “$name”"

private val TradingAccount.viewOnly: Boolean get() = nativeProfile.contains("\"read_only\":true")

private fun TradingAccount.byLine(): String =
    "${where().replaceFirstChar(Char::uppercase)}, by ${mode.label}" + if (viewOnly) ", view only" else ""

@Composable
private fun StatusDot(link: Link) {
    val colour = when (link) { Link.CONNECTED -> ProfitGreen; Link.CONNECTING -> WarnAmber; Link.DOWN -> LossRed }
    Box(Modifier.size(10.dp).clip(CircleShape).background(colour))
}

/** The account in use: who it is, whether the broker has it, and Log in again. */
@Composable
private fun CurrentAccountCard(account: TradingAccount, status: AccountStatus, onLogin: () -> Unit, onNickname: (() -> Unit)? = null) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        Modifier.fillMaxWidth().testTag("current-account"), shape = RoundedCornerShape(Radius.card), color = scheme.surface,
        border = BorderStroke(1.dp, if (status.link == Link.DOWN) LossRed.copy(alpha = 0.6f) else scheme.outline),
    ) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text("In use", style = MaterialTheme.typography.labelLarge, color = scheme.onSurfaceVariant)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(account.name, style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                if (onNickname != null) androidx.compose.material3.TextButton(onClick = onNickname, modifier = Modifier.heightIn(min = MinTap).testTag("account-nickname")) { Text("Nickname") }
            }
            Hint(account.byLine())
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                StatusDot(status.link)
                Text(status.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.testTag("account-status"))
            }
            Text(status.detail, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
            val login = if (account.mtLogin > 0) "Log in again" else "Reconnect"
            if (status.link == Link.CONNECTED) OutlinedButton(onClick = onLogin, shape = RoundedCornerShape(Radius.control),
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("login-again")) { Text(login) }
            else Button(onClick = onLogin, shape = RoundedCornerShape(Radius.control),
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("login-again")) { Text(login) }
        }
    }
}

/** Another saved account: one tap opens its login. */
@Composable
private fun AccountRow(account: TradingAccount, status: String? = null, onNickname: () -> Unit, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = MinTap).clip(RoundedCornerShape(Radius.control)).clickable(onClick = onClick)
            .testTag("account-${account.id}").padding(vertical = Space.s),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(account.name, style = MaterialTheme.typography.titleMedium)
            Hint(account.byLine())
            if (status != null) Text(status, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, modifier = Modifier.testTag("account-state-${account.id}"))
        }
        androidx.compose.material3.TextButton(onClick = onNickname, modifier = Modifier.heightIn(min = MinTap)) { Text("Nickname") }
        Text("Log in", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f))
}

/**
 * The same account with a fresh login: the password typed (or the saved one
 * when left blank) and, for the MT5 emulator, newer connection details from
 * the hub when there are any. Its id and name stay, so it stays the same row.
 */
internal fun withNewLogin(account: TradingAccount, password: String, fresh: TradingAccount? = null): TradingAccount {
    val pw = password.ifEmpty { account.mtPassword }
    require(account.mtLogin <= 0 || pw.isNotEmpty()) { "Enter your MT5 password" }
    return (fresh ?: account).copy(id = account.id, name = account.name, mtPassword = pw)
}

/**
 * What a login attempt reports for diagnosis: which account, how it connects
 * and how far it got. Whether a password was typed or saved is a yes or no;
 * the password itself, and anything else that signs in, is never in here.
 */
internal fun loginReport(account: TradingAccount, typed: String, stage: String): Map<String, String> = mapOf(
    "mt5.login" to account.mtLogin.toString(),
    "mt5.server" to account.mtServer,
    "mt5.mode" to account.mode.name,
    "login.stage" to stage,
    "login.typed_new" to typed.isNotEmpty().toString(),
    "login.has_saved" to account.mtPassword.isNotEmpty().toString(),
    "login.has_profile" to account.nativeProfile.isNotBlank().toString(),
    "login.address_count" to account.nativeAddress.split(',').count { it.isNotBlank() }.toString(),
)

/** What switching to another account says before it happens: which account is left, and that it stops trading on its own. */
internal data class SwitchWords(val warning: String, val action: String, val loud: Boolean)

/**
 * Null when [inUse] (logging in to the same account is not a switch). An
 * armed account being left is named in the warning and on the button, so
 * nobody leaves one armed, or arms another, by accident.
 */
internal fun switchWords(inUse: Boolean, leavingName: String?, toName: String, armed: Boolean): SwitchWords? {
    if (inUse) return null
    val leaving = leavingName?.takeIf { it.isNotBlank() } ?: "the account in use"
    return if (armed) SwitchWords(
        "$leaving is armed and trading on its own. Switching disarms it, and $toName starts disarmed until you arm it.",
        "Disarm $leaving and switch", loud = true,
    ) else SwitchWords("This leaves $leaving. $toName starts disarmed until you arm it.", "Switch to $toName", loud = false)
}

/** Logs [account] in again: new password, refreshed emulator details where the hub can give them, then reconnects. */
private suspend fun logIn(context: Context, prefs: Prefs, session: CoreSession?, account: TradingAccount, password: String): TradingAccount {
    val traceId = com.golddesk.mobile.hub.OtelReporter.newTraceId()
    val startMs = System.currentTimeMillis()
    var stage = "check"
    fun report(ok: Boolean, error: Throwable? = null, extra: Map<String, String> = emptyMap()) = com.golddesk.mobile.hub.OtelReporter.emit(
        context, name = "mt5.login.again", startMs = startMs, ok = ok, errorMessage = error?.message ?: error?.javaClass?.simpleName,
        traceId = traceId,
        attributes = loginReport(account, password, stage) + extra +
            mapOf("engine.login_before" to (session?.state?.login ?: 0L).toString(), "error.class" to error?.javaClass?.simpleName.orEmpty()),
    )
    return try {
        val base = withNewLogin(account, password)
        val signedIn = HubRuntime.session(context)?.auth?.state?.value is HubAuthState.SignedIn
        var profile = "kept"
        val updated = if (account.connectionMode == ConnectionMode.NATIVE && account.mtLogin > 0 && (signedIn || account.nativeProfile.isBlank())) {
            stage = "profile"
            val fresh = runCatching { emulatorAccount(context, account.mtLogin, account.mtServer, base.mtPassword, account.name, account.viewOnly, traceId = traceId) }
            profile = if (fresh.isSuccess) "refreshed" else "refresh failed: ${fresh.exceptionOrNull()?.message}"
            // Details already saved still work when the hub cannot be reached.
            fresh.map { withNewLogin(account, base.mtPassword, it) }.getOrElse { if (account.nativeProfile.isNotBlank()) base else throw it }
        } else base
        stage = "switch"
        switchToAccount(context, prefs, session, updated)
        stage = "done"
        report(ok = true, extra = mapOf("login.profile" to profile, "hub.signed_in" to signedIn.toString(),
            "login.saved_after" to (prefs.accounts.firstOrNull { it.id == updated.id }?.mtPassword?.isNotEmpty() == true).toString(),
            "login.active_after" to (prefs.activeAccount?.mtLogin ?: 0L).toString()))
        updated
    } catch (error: Throwable) {
        if (error is kotlinx.coroutines.CancellationException) throw error
        report(ok = false, error = error)
        throw error
    }
}

@Composable
private fun LoginSheet(
    prefs: Prefs, session: CoreSession?, account: TradingAccount, inUse: Boolean,
    onDismiss: () -> Unit, onLoggedIn: (TradingAccount) -> Unit, onRemove: () -> Unit,
    /** The account in use now, which a switch leaves. */
    leaving: TradingAccount? = null,
) {
    val accountsRunning by EngineService.accountsRunning.collectAsState()
    val severalOn = prefs.runSeveralAccounts && prefs.engineMode == "phone"
    val switching = if (severalOn && !inUse) com.golddesk.mobile.engine.SeveralAccounts.switchWords(
        leaving, account, com.golddesk.mobile.engine.SeveralAccounts.withScreen(accountsRunning, leaving?.storageKey, session?.state?.engine?.armed, session?.state?.login ?: 0L), prefs.keepRunningIds,
    ).let { SwitchWords(it.warning, it.action, it.loud) }
    else switchWords(inUse, leaving?.name, account.name, armed = session?.state?.engine?.armed == true)
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptic = rememberHaptic()
    var password by remember { mutableStateOf("") }
    var show by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val saved = account.mtPassword.isNotEmpty()
    val mode = account.mode

    fun go() {
        busy = true; error = null
        scope.launch {
            runCatching { logIn(context, prefs, session, account.copy(connectionMode = mode), password) }
                .onSuccess { haptic(Haptic.Confirm); password = ""; onLoggedIn(it) }
                .onFailure { haptic(Haptic.Reject); error = it.message ?: "Could not log in. Check the password and try again." }
            busy = false
        }
    }

    AppSheet(onDismiss = { if (!busy) onDismiss() }) {
        Text(if (account.mtLogin > 0) "Log in to ${account.name}" else "Reconnect ${account.name}", style = MaterialTheme.typography.headlineSmall)
        Hint(account.byLine())
        if (account.mtLogin > 0) OutlinedTextField(
            password, { password = it; error = null }, label = { Text("MT5 password") }, singleLine = true,
            visualTransformation = if (show) VisualTransformation.None else PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
            trailingIcon = { TextButton(onClick = { show = !show }) { Text(if (show) "Hide" else "Show") } },
            supportingText = { Text((if (saved) "Leave it empty to use the saved one. " else "") + "Stays on this phone. ${BuildConfig.BRAND_NAME} never sees it.") },
            modifier = Modifier.fillMaxWidth().testTag("login-password"),
        )
        // A switch is never silent: it names the account being left, and says so loudly when that one is armed.
        switching?.let { w ->
            if (w.loud) Surface(
                shape = RoundedCornerShape(Radius.panel), color = WarnAmber.copy(alpha = 0.12f),
                border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.45f)), modifier = Modifier.fillMaxWidth().testTag("switch-armed-warning"),
            ) { Text(w.warning, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(Space.m)) }
            else Hint(w.warning)
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        Button(onClick = ::go, enabled = !busy, shape = RoundedCornerShape(Radius.control),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("login-go")) {
            Text(if (busy) "Logging in…" else switching?.action ?: if (account.mtLogin > 0) "Log in" else "Reconnect")
        }
        Hint(if (severalOn) "Logging in never places a trade and never arms an account." else "Logging in never places a trade. The account starts disarmed.")
        if (!inUse) TextButton(onClick = onRemove, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("remove-${account.id}")) {
            Text("Remove this account…", color = MaterialTheme.colorScheme.error)
        }
    }
}

/** A saved account as a plain row, for the gallery: the one in use labelled, the others offering Log in. */
@Composable
internal fun ConnectionRow(account: TradingAccount, inUse: Boolean, onClick: () -> Unit = {}) {
    if (inUse) CurrentAccountCard(account, accountStatus(true, true, 10_240.0, "USD", null, null, null, true), onClick)
    else AccountRow(account, onNickname = {}, onClick = onClick)
}

@Composable
internal fun RemoveConnectionSheet(account: TradingAccount, onDismiss: () -> Unit, onRemove: () -> Unit) {
    DestructiveConfirmSheet(
        title = "Remove ${account.name}?",
        body = removeConnectionWords(account),
        confirm = "Remove ${account.name}",
        onConfirm = onRemove,
        onDismiss = onDismiss,
    )
}

/** What removing a saved connection does, and what it leaves alone. */
internal fun removeConnectionWords(account: TradingAccount): String =
    "This deletes the saved connection to ${account.where()} from this phone, with anything saved to sign in to it. " +
        "The broker account, its positions and its orders are not touched. To use it again, add it again."

/** A nickname for a saved account ("Prop 1", "Live gold"), so four or more tell apart in the menu. */
@Composable
private fun NicknameDialog(account: TradingAccount, onDismiss: () -> Unit, onSave: (String) -> Unit) {
    var typed by remember(account.id) { mutableStateOf(account.name) }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Nickname") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                androidx.compose.material3.OutlinedTextField(
                    typed, { typed = it.take(com.golddesk.mobile.data.Accounts.NICKNAME_MAX) }, singleLine = true,
                    label = { Text("What you call it") }, modifier = Modifier.fillMaxWidth().testTag("nickname-field"),
                )
                Hint(if (account.mtLogin > 0) "${account.mtLogin} on ${account.mtServer}. Left blank, it shows the login and server." else "Shown in the menu's account picker.")
            }
        },
        confirmButton = { androidx.compose.material3.TextButton(onClick = { onSave(typed) }, modifier = Modifier.testTag("nickname-save")) { Text("Save") } },
        dismissButton = { androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
