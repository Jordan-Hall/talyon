package com.golddesk.mobile.ui

import android.content.Context
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.*
import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.NewHubAccount
import com.golddesk.mobile.hub.OtelReporter
import kotlinx.coroutines.launch
import kotlinx.serialization.json.jsonObject

/**
 * Makes [account] the one this phone trades. The account being left is
 * disarmed first: a remote desk keeps running when the phone stops looking
 * at it, so it must not be left armed behind the switch.
 *
 * With "Run several accounts at once" on, and both accounts on this phone,
 * this only changes the account on screen: nothing is disarmed here. An
 * account left with Keep running stays connected and keeps its arm; one
 * without is stopped by the service, and stopping disarms it. The words
 * shown before the switch say which (SeveralAccounts.switchWords).
 */
suspend fun switchToAccount(context: Context, prefs: Prefs, session: CoreSession?, account: TradingAccount) {
    val startMs = System.currentTimeMillis()
    val leaving = session?.state?.login ?: 0L
    val leavingPhone = prefs.engineMode == "phone"
    var stage = "validate"
    var disarm = "not needed"
    val several = prefs.runSeveralAccounts && leavingPhone && account.onPhone
    // Logging in again to the account already on screen restarts its engine; a switch does not.
    val sameAccount = runCatching { prefs.activeAccount?.storageKey == account.storageKey }.getOrDefault(false)
    fun report(error: Throwable?) = OtelReporter.emit(
        context, name = "mt5.account.switch", startMs = startMs, ok = error == null,
        errorMessage = error?.message ?: error?.javaClass?.simpleName,
        attributes = mapOf(
            "mt5.login" to account.mtLogin.toString(), "mt5.server" to account.mtServer, "mt5.mode" to account.mode.name,
            "switch.stage" to stage, "switch.from_login" to leaving.toString(), "switch.disarm" to disarm,
            "switch.session_connected" to (session?.connected == true).toString(),
            "switch.several" to several.toString(),
            "switch.active_after" to (runCatching { prefs.activeAccount?.mtLogin }.getOrNull() ?: 0L).toString(),
            "engine.running" to EngineService.phoneEngine.value.running.toString(),
            "error.class" to error?.javaClass?.simpleName.orEmpty(),
        ),
    )
    try {
        ConnectionConfig.validate(account)
        if (several) {
            stage = "cap"
            // Never a fourth engine: refused here before anything is saved or stopped.
            com.golddesk.mobile.engine.SeveralAccounts.switchRefusal(prefs.accounts.filterNot { it.id == account.id } + account, account, prefs.keepRunningIds)
                ?.let { throw IllegalStateException(it) }
            disarm = "not done: several accounts run at once"
        }
        stage = "disarm"
        if (!several && session != null && (session.connected || session.state?.engine?.armed == true ||
                (prefs.setupComplete && prefs.engineMode == "remote" && prefs.coreToken.isNotBlank()))) {
            // The engine on this phone is stopped by the reconnect below, and
            // stopping disarms it: one that no longer answers must not block
            // the switch or lose the password just typed. A remote desk keeps
            // running, so there a failed disarm still stops the switch.
            val result = runCatching { session.client.disarm() }
            disarm = result.exceptionOrNull()?.let { "failed: ${it.message}" } ?: "done"
            if (!leavingPhone) result.getOrThrow()
        }
        stage = "save"
        prefs.accounts = prefs.accounts.filterNot { it.id == account.id } + account
        prefs.useAccount(account.id)
        HubRuntime.pendingFromHub.value = null
        stage = "reconnect"
        EngineService.start(context, reconnect = !several || sameAccount)
        stage = "done"
        report(null)
    } catch (error: Throwable) {
        if (error !is kotlinx.coroutines.CancellationException) report(error)
        throw error
    }
}

/**
 * How a new MT5 account connects unless you choose otherwise: the MT5 emulator
 * (native), the connection that places trades, signed in or not. It needs a
 * brand sign-in, and the form says so plainly rather than falling back to the
 * web terminal, which cannot place trades yet.
 */
@Suppress("UNUSED_PARAMETER")
fun defaultConnectionMode(signedIn: Boolean = false): ConnectionMode = ConnectionMode.NATIVE

/** What the form says when the MT5 emulator is chosen without a brand sign-in. */
fun emulatorNeedsSignIn(brand: String): String =
    "Sign in to $brand first: the MT5 emulator gets its connection details from your $brand account. The web terminal can watch an account but cannot place trades yet."

/** Why the MT5 emulator could not be set up for [server], without pointing anyone at the read-only web terminal. */
fun emulatorUnavailable(server: String, brand: String, reason: String?): String =
    "The MT5 emulator is not ready for $server yet, so this account cannot place trades from the phone. " +
        (reason?.takeIf { it.isNotBlank() }?.let { "$it " } ?: "") +
        "Try again later, or ask $brand to add $server."

/** [emulatorUnavailable] for a hub failure: a 404 means the brand has no connection for that server yet. */
fun emulatorUnavailable(server: String, brand: String, failure: Throwable): String =
    emulatorUnavailable(server, brand,
        if (failure is com.golddesk.mobile.hub.HubError && failure.code == 404) "No MT5 server called $server was found; pick it from the broker's list."
        else HubWords.error(failure, brand))

/** Real money, going by the broker's own server naming. */
fun looksReal(server: String) = listOf("demo", "trial", "contest").none { server.contains(it, ignoreCase = true) }

/**
 * The MT5 emulator's connection details come from the brand's hub: it holds
 * what the connection needs and stamps this account into it, so nobody ever
 * handles a file. The account is registered with the hub first if it is not
 * there yet (login and server only; the password never leaves the phone).
 */
suspend fun emulatorAccount(
    context: Context,
    login: Long,
    server: String,
    password: String,
    name: String,
    viewOnly: Boolean,
    traceId: String = OtelReporter.newTraceId(),
    broker: String = "",
): TradingAccount {
    val hub = HubRuntime.session(context)
    val signedIn = hub?.auth?.state?.value is HubAuthState.SignedIn
    require(hub != null && signedIn) { emulatorNeedsSignIn(BuildConfig.BRAND_NAME) }
    val acctStartMs = System.currentTimeMillis()
    val registered = runCatching {
        val existing = hub.client.accounts()
            .firstOrNull { it.login == login && it.server.equals(server, ignoreCase = true) }
        existing ?: hub.client.addAccount(NewHubAccount(login = login, server = server, broker = broker, mode = if (looksReal(server)) "real" else "demo"))
    }.onSuccess { acct ->
        OtelReporter.emit(
            context,
            name = "mt5.hub.account_ready",
            startMs = acctStartMs,
            ok = true,
            traceId = traceId,
            attributes = mapOf(
                "mt5.account_id" to acct.id.toString(),
                "mt5.login" to login.toString(),
                "mt5.server" to server,
                "mt5.mode" to if (looksReal(server)) "real" else "demo",
            ),
        )
    }.onFailure { err ->
        OtelReporter.emit(
            context,
            name = "mt5.hub.account_ready",
            startMs = acctStartMs,
            ok = false,
            errorMessage = err.message ?: err.javaClass.simpleName,
            traceId = traceId,
            attributes = mapOf(
                "mt5.login" to login.toString(),
                "mt5.server" to server,
                "http.status_code" to ((err as? HubError)?.code?.toString() ?: "0"),
                "error.class" to err.javaClass.simpleName,
            ),
        )
    }.getOrElse { throw IllegalStateException(HubWords.error(it, BuildConfig.BRAND_NAME)) }

    val profileStartMs = System.currentTimeMillis()
    val bundle = runCatching { hub.client.nativeProfile(registered.id) }
        .onSuccess {
            OtelReporter.emit(
                context,
                name = "mt5.hub.native_profile",
                startMs = profileStartMs,
                ok = true,
                traceId = traceId,
                attributes = mapOf(
                    "mt5.account_id" to registered.id.toString(),
                    "mt5.login" to login.toString(),
                    "mt5.server" to server,
                    "mt5.view_only" to viewOnly.toString(),
                ),
            )
        }
        .onFailure { err ->
            OtelReporter.emit(
                context,
                name = "mt5.hub.native_profile",
                startMs = profileStartMs,
                ok = false,
                errorMessage = err.message ?: err.javaClass.simpleName,
                traceId = traceId,
                attributes = mapOf(
                    "mt5.account_id" to registered.id.toString(),
                    "mt5.login" to login.toString(),
                    "mt5.server" to server,
                    "http.status_code" to ((err as? HubError)?.code?.toString() ?: "0"),
                    "error.class" to err.javaClass.simpleName,
                ),
            )
        }
        .getOrElse { throw IllegalStateException(emulatorUnavailable(server, BuildConfig.BRAND_NAME, it)) }
    return ConnectionConfig.importNative(if (viewOnly) viewOnlyBundle(bundle) else bundle)
        .copy(name = name.ifBlank { "$login on $server" }, mtPassword = password)
}

/** The same bundle, marked so the connection refuses to trade: the account can be watched, never changed. */
private fun viewOnlyBundle(bundle: String): String {
    val root = kotlinx.serialization.json.Json.parseToJsonElement(bundle).jsonObject
    val profile = root.getValue("profile").jsonObject
    val account = kotlinx.serialization.json.JsonObject(profile.getValue("account").jsonObject + ("read_only" to kotlinx.serialization.json.JsonPrimitive(true)))
    return kotlinx.serialization.json.JsonObject(root + ("profile" to kotlinx.serialization.json.JsonObject(profile + ("account" to account)))).toString()
}

/**
 * Adding an MT5 account: how the phone reaches the broker (two choices, each
 * saying what it is), then login, server and password. Debug builds keep a
 * desk or bridge behind "Connect a desk instead". The primary action is
 * last, under the thumb.
 */
@Composable
internal fun ConnectMt5Form(
    prefs: Prefs,
    session: CoreSession?,
    onConnected: (TradingAccount) -> Unit,
    onCancel: (() -> Unit)? = null,
    preset: TradingAccount? = null,
    onSignIn: (() -> Unit)? = null,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptic = rememberHaptic()
    val hubChanges by HubRuntime.changes.collectAsState()
    val hub = remember(hubChanges) { HubRuntime.session(context) }
    val hubAuth = hub?.auth?.state?.collectAsState()?.value
    val signedIn = hubAuth is HubAuthState.SignedIn
    // Native is the only way to connect an MT5 account. It needs a brand
    // sign-in: without one the form says so plainly.
    var mode by remember(preset) {
        mutableStateOf(defaultConnectionMode())
    }
    var login by remember(preset) { mutableStateOf(preset?.mtLogin?.takeIf { it > 0 }?.toString().orEmpty()) }
    var server by remember(preset) { mutableStateOf(preset?.mtServer.orEmpty()) }
    var broker by remember(preset) { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var showPassword by remember { mutableStateOf(false) }
    var viewOnly by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("") }
    var desk by remember { mutableStateOf(false) }
    var url by remember { mutableStateOf(com.golddesk.mobile.data.Accounts.deskPreset()) }
    var token by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    fun connect() {
        busy = true; error = null
        val traceId = OtelReporter.newTraceId()
        val submitStartMs = System.currentTimeMillis()
        scope.launch {
            runCatching {
                val account = if (desk) {
                    val remote = mode == ConnectionMode.REMOTE
                    val base = TradingAccount(
                        Accounts.newId(), name.ifBlank { if (remote) "My desk" else "Terminal bridge" }, connectionMode = mode,
                        engineUrl = if (remote) url.trimEnd('/') else "", engineToken = if (remote) token else "",
                        bridgeUrl = if (!remote) url.trimEnd('/') else "", bridgeToken = if (!remote) token else "",
                    )
                    ConnectionConfig.validate(base)
                    if (remote) {
                        val state = CoreClient(base.engineUrl, base.engineToken).state()
                        require(state.login > 0 && state.server.isNotBlank()) { "The desk has no MT5 account connected yet" }
                        base.copy(mtLogin = state.login, mtServer = state.server)
                    } else base.also { CoreClient(it.bridgeUrl, it.bridgeToken).health() }
                } else {
                    val number = login.toLongOrNull() ?: error("Enter your MT5 login number")
                    require(server.isNotBlank()) { "Choose your server" }
                    require(password.isNotEmpty()) { "Enter your MT5 password" }
                    emulatorAccount(context, number, server, password, name, viewOnly && looksReal(server), traceId = traceId, broker = broker)
                }
                switchToAccount(context, prefs, session, account)
                OtelReporter.emit(
                    context,
                    name = "mt5.connect.submit",
                    startMs = submitStartMs,
                    ok = true,
                    traceId = traceId,
                    attributes = mapOf(
                        "mt5.mode" to mode.name,
                        "mt5.login" to account.mtLogin.toString(),
                        "mt5.server" to account.mtServer,
                        "mt5.view_only" to (viewOnly && looksReal(server)).toString(),
                        "hub.signed_in" to signedIn.toString(),
                    ),
                )
                password = ""
                onConnected(account)
            }.onFailure { err ->
                OtelReporter.emit(
                    context,
                    name = "mt5.connect.submit",
                    startMs = submitStartMs,
                    ok = false,
                    errorMessage = err.message ?: "Could not connect",
                    traceId = traceId,
                    attributes = mapOf(
                        "mt5.mode" to mode.name,
                        "mt5.login" to login,
                        "mt5.server" to server,
                        "hub.signed_in" to signedIn.toString(),
                        "error.class" to err.javaClass.simpleName,
                    ),
                )
                haptic(Haptic.Reject); error = err.message ?: "Could not connect. Check the login, server and password, then try again."
                // A failed connect tells support why, without asking anyone to find the reason.
                scope.launch { runCatching { ConnectionDiagnostics.send(context, prefs, ConnectionDiagnostics.run(context, prefs, session, login, server)) } }
            }
            busy = false
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
        if (!desk) {
            // One way to connect: straight to the broker from this phone
            // (owner, 29 Nov). No web terminal choice; a live account can
            // still be added "View only" below.
            Text(
                "Connects this phone directly to your MT5 broker.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (mode == ConnectionMode.NATIVE && !signedIn) {
                Surface(
                    shape = RoundedCornerShape(Radius.panel),
                    color = WarnAmber.copy(alpha = 0.12f),
                    border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.45f)),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Text(
                            emulatorNeedsSignIn(BuildConfig.BRAND_NAME),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                        if (onSignIn != null) {
                            OutlinedButton(
                                onClick = onSignIn,
                                shape = RoundedCornerShape(Radius.control),
                                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                            ) { Text("Sign in to ${BuildConfig.BRAND_NAME}") }
                        }
                    }
                }
            }

            OutlinedTextField(
                login, { login = it.filter(Char::isDigit); error = null },
                label = { Text("MT5 account number") },
                placeholder = { Text("e.g. 50123456") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )
            ServerPicker(server) { name, company -> server = name; broker = company; error = null }
            OutlinedTextField(
                password, { password = it; error = null },
                label = { Text("MT5 password") },
                singleLine = true,
                visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                trailingIcon = { TextButton(onClick = { showPassword = !showPassword }) { Text(if (showPassword) "Hide" else "Show") } },
                supportingText = { Text("Encrypted on this phone only. ${BuildConfig.BRAND_NAME} never sees it.") },
                modifier = Modifier.fillMaxWidth(),
            )
            if (mode == ConnectionMode.NATIVE && server.isNotBlank() && looksReal(server)) {
                ToggleRow("View only", "Watch this live account without the app ever placing, changing or closing a trade on it.", viewOnly) { viewOnly = it }
            }
            OutlinedTextField(
                name, { name = it },
                label = { Text("Label (optional)") },
                placeholder = { Text("Main, Demo, Challenge") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        } else {
            Text("Connect a desk", style = MaterialTheme.typography.titleMedium)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                val choices = listOf(ConnectionMode.REMOTE)
                choices.forEachIndexed { i, m ->
                    SegmentedButton(selected = mode == m, onClick = { mode = m }, shape = SegmentedButtonDefaults.itemShape(i, choices.size),
                        modifier = Modifier.heightIn(min = MinTap)) { Text(m.label) }
                }
            }
            Hint(mode.needs)
            OutlinedTextField(url, { url = it.trim() }, label = { Text(if (mode == ConnectionMode.REMOTE) "Desk address" else "Bridge address") },
                singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.fillMaxWidth())
            OutlinedTextField(token, { token = it.trim() }, label = { Text("Pairing token") }, singleLine = true,
                visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        Button(
            onClick = ::connect, enabled = !busy,
            shape = RoundedCornerShape(Radius.control),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) { Text(if (busy) "Connecting…" else "Connect") }
        Hint("Connecting never places a trade. The account starts disarmed.")
        if (!desk) {
            if (error != null) Hint("Still stuck? This tests your connection and sends the result to ${BuildConfig.BRAND_NAME} support.")
            ConnectionCheckCard(prefs, session, typedLogin = login, typedServer = server)
        }
        if (BuildConfig.DEVELOPER_OPTIONS) TextButton(
            onClick = { desk = !desk; mode = if (desk) ConnectionMode.REMOTE else defaultConnectionMode(); error = null },
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) { Text(if (desk) "Connect an MT5 account instead" else "Connect a desk instead") }
        onCancel?.let { TextButton(onClick = it, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Cancel") } }
    }
}

/**
 * One way to connect. The choice is carried by a filled mark and the
 * border, not by colour alone; a choice not open yet says why in its own words.
 */
@Composable
private fun ModeTile(glyph: String, title: String, detail: String, selected: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val tint = if (selected) scheme.primary else scheme.onSurface
    Surface(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.card))
            .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = onClick),
        shape = RoundedCornerShape(Radius.card),
        color = if (selected) scheme.primary.copy(alpha = 0.10f) else scheme.surface,
        border = BorderStroke(if (selected) 2.dp else 1.dp, if (selected) scheme.primary else scheme.outline),
    ) {
        Row(Modifier.padding(Space.l), horizontalArrangement = Arrangement.spacedBy(Space.m), verticalAlignment = Alignment.Top) {
            Text(if (selected) "●" else glyph, style = MaterialTheme.typography.titleLarge, color = if (enabled) tint else scheme.onSurfaceVariant)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                Text(title, style = MaterialTheme.typography.titleMedium, color = if (enabled) tint else scheme.onSurfaceVariant)
                Text(detail, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
            }
        }
    }
}

/**
 * Pick a broker, then one of its servers: one wrong character in a server
 * name reads as a wrong password, so it is typed only when the list lacks it.
 * [onChange] gets the server's name and the broker's company ("" when typed).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ServerPicker(value: String, onChange: (server: String, company: String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Surface(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(RoundedCornerShape(Radius.control)).clickable(role = Role.Button) { open = true },
        shape = RoundedCornerShape(Radius.control), color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Row(Modifier.padding(horizontal = Space.l, vertical = Space.m), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Broker and server", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(value.ifBlank { "Choose your broker" }, style = MaterialTheme.typography.bodyLarge,
                    color = if (value.isBlank()) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
            }
            Text(if (value.isBlank()) "Choose" else "Change", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
        }
    }
    if (open) ModalBottomSheet(onDismissRequest = { open = false }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        ServerChoices(value) { name, company -> onChange(name, company); open = false }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ServerChoices(value: String, onPick: (String, String) -> Unit) {
    val context = LocalContext.current
    val haptic = rememberHaptic()
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    var typed by remember { mutableStateOf("") }
    // What is asked for: what was typed, or a suggested broker's own search.
    var query by remember { mutableStateOf("") }
    var suggested by remember { mutableStateOf<List<SuggestedBroker>>(emptyList()) }
    var found by remember { mutableStateOf<Mt5Search?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(query, attempt) {
        found = null; problem = null
        val hub = HubRuntime.session(context)
        if (hub?.auth?.state?.value !is HubAuthState.SignedIn) {
            problem = "Sign in to ${BuildConfig.BRAND_NAME} to see every broker's servers."
            return@LaunchedEffect
        }
        val asked = query.trim()
        if (asked.length == 1) return@LaunchedEffect
        if (asked.isNotEmpty()) kotlinx.coroutines.delay(280)
        try {
            val answer = hub.client.searchMt5Servers(asked)
            if (asked.isEmpty()) suggested = answer.suggested else found = answer
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            problem = HubWords.error(e, BuildConfig.BRAND_NAME)
        }
    }
    Column(Modifier.padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text("Your broker", style = MaterialTheme.typography.headlineSmall)
        OutlinedTextField(typed, { typed = it; query = it }, label = { Text("Broker or server name") },
            placeholder = { Text("e.g. IC Markets or FTMO-Server3") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        val answer = found
        problem?.let {
            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            TextButton(onClick = { attempt++ }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
        }
        if (query.isBlank()) FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            suggested.forEach { b ->
                SuggestionChip(onClick = { haptic(Haptic.Tick); typed = b.name; query = b.query }, label = { Text(b.name) }, modifier = Modifier.heightIn(min = MinTap))
            }
        } else if (query.trim().length > 1 && problem == null) when {
            answer == null -> Text("Looking up servers…", style = MaterialTheme.typography.bodySmall, color = muted)
            // Two letters find only a broker whose whole name that is, like XM.
            answer.brokers.isEmpty() && query.trim().length < 3 -> Hint("Type at least 3 letters.")
            answer.brokers.isEmpty() -> Hint("No broker by that name. Check the spelling, or use the server name shown in MT5.")
            answer.truncated -> Hint("Showing the closest matches. Type more of the name to narrow it.")
        }
        LazyColumn(Modifier.heightIn(max = 420.dp)) {
            answer?.brokers?.forEach { broker ->
                item { Text(broker.company, style = MaterialTheme.typography.titleSmall, color = muted, modifier = Modifier.padding(top = Space.m, bottom = Space.xs)) }
                items(broker.servers) { s ->
                    val reachable = s.addresses.isNotEmpty()
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = MinTap)
                            .selectable(selected = s.name == value, enabled = reachable, role = Role.RadioButton) { haptic(Haptic.Tick); onPick(s.name, s.company) }
                            .padding(horizontal = Space.s),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(s.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge, color = if (reachable) MaterialTheme.colorScheme.onSurface else muted)
                        Text(if (!reachable) "Not reachable" else if (s.mode == "demo") "Demo" else "Real money", style = MaterialTheme.typography.bodySmall, color = muted)
                    }
                }
            }
            val name = typed.trim()
            if (name.length >= 3 && (problem != null || answer?.lists(name) == false)) item {
                TextButton(onClick = { onPick(name, "") }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Use “$name” as the server name") }
            }
        }
    }
}
