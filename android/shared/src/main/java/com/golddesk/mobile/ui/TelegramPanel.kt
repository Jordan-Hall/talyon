package com.golddesk.mobile.ui

import com.golddesk.mobile.BuildConfig

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.TelegramStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.text.DateFormat
import java.util.Date

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun NativeTelegramPanel(
    session: CoreSession,
    onChannels: () -> Unit,
    onChannelAdded: () -> Unit = {},
) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val prefs = remember(context) { com.golddesk.mobile.data.Prefs(context) }
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val uriHandler = LocalUriHandler.current
    var status by remember(session) { mutableStateOf(TelegramStatus()) }
    var loaded by remember(session) { mutableStateOf(false) }
    var readFailed by remember(session) { mutableStateOf(false) }
    var requestDetail by remember(session) { mutableStateOf<String?>(null) }
    var requestError by remember(session) { mutableStateOf<String?>(null) }
    var busy by remember(session) { mutableStateOf(false) }
    var observation by remember(session) { mutableIntStateOf(0) }
    var now by remember(session) { mutableLongStateOf(System.currentTimeMillis()) }
    var setupStep by remember(session) { mutableIntStateOf(0) }
    var usePhoneFromQr by remember(session) { mutableStateOf(false) }
    var details by remember(session) { mutableStateOf(false) }
    var confirmStop by remember(session) { mutableStateOf(false) }
    var apiId by remember(session) { mutableStateOf(prefs.telegramApiId) }
    var apiHash by remember(session) { mutableStateOf(prefs.telegramApiHash) }
    var storagePassword by remember(session) { mutableStateOf("") }
    var storagePasswordUsed by remember(session) { mutableStateOf(false) }
    var rememberApi by remember { mutableStateOf(true) }
    var legacyStorage by remember { mutableStateOf(false) }
    var chatSearch by remember { mutableStateOf("") }
    var chatFilter by remember { mutableStateOf("all") } // "all" | "added" | "active" | "new"
    var parserOpen by remember { mutableStateOf(false) }
    var parserSample by remember { mutableStateOf("") }
    var addingChat by remember { mutableStateOf(false) }
    /** Chat currently choosing Off / Ask me / Auto in the inline picker sheet. */
    var pickingModeFor by remember(session) { mutableStateOf<com.golddesk.mobile.data.TelegramChat?>(null) }
    /** A plain confirmation (a channel added), kept apart from errors. */
    var info by remember(session) { mutableStateOf<String?>(null) }
    /** Channel id → configured mode ("off", "notify", "auto") for chats already on the engine. */
    var addedModes by remember(session) { mutableStateOf<Map<Long, String>>(emptyMap()) }
    val added: Set<Long> = addedModes.keys
    var value by remember(session, status.authorization) { mutableStateOf("") }

    LaunchedEffect(session, observation, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            do {
                if (!busy) {
                    try {
                        // GET /telegram reads the controller snapshot; it never starts a client.
                        val snapshot = session.client.telegramStatus()
                        if (!busy) {
                            status = snapshot
                            loaded = true
                            readFailed = false
                        }
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        readFailed = true
                        break
                    }
                }
                delay(2_500)
            } while (status.running || busy)
        }
    }
    LaunchedEffect(status.retryAfterMs, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            do {
                now = System.currentTimeMillis()
                if (now >= status.retryAfterMs) break
                delay(1_000)
            } while (true)
        }
    }
    LaunchedEffect(session, status.authorization) {
        if (status.authorization == "authorizationStateReady") {
            // Signed in: connect again by itself after the engine restarts. Not with keys or a
            // storage password typed for this once, which are not kept to connect with.
            val kept = storagePasswordUsed.not() && (rememberApi || apiId.isEmpty())
            if (prefs.engineMode == "phone" && kept) prefs.setTelegramLinked(prefs.connection.storageKey, true)
            try { addedModes = session.client.settings().signalChannels.associate { it.id to it.mode } } catch (e: CancellationException) { throw e } catch (_: Exception) { }
        }
    }
    val paused = status.retryAfterMs > now
    val canAct = loaded && !readFailed && !busy && !status.requestPending && !paused

    fun action(body: JsonObject) {
        if (busy || !loaded || readFailed) return
        busy = true
        requestError = null
        requestDetail = null
        scope.launch {
            try {
                status = session.client.telegramAction(body)
                value = ""
                storagePassword = ""
                if (status.running) setupStep = 0
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                value = ""
                storagePassword = ""
                requestDetail = (e as? CoreError)?.detail
                requestError = if (e is CoreError) telegramProblem(e.detail)
                    else "We couldn't confirm that request. Check the connection status before trying again."
                readFailed = true
            } finally {
                busy = false
                observation++
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        WorkspaceCard {
            Text("Personal Telegram", style = MaterialTheme.typography.titleLarge)
            val tone = telegramTone(loaded, readFailed, paused, status)
            Text(
                "● " + when {
                    readFailed -> "Engine starting…"
                    !loaded -> "Checking status…"
                    paused -> "Sign-in paused"
                    else -> telegramTitle(status)
                },
                style = MaterialTheme.typography.titleMedium,
                color = when (tone) { 2 -> Palette.up; 1 -> WarnAmber; else -> Palette.down },
            )
            if (status.authorization == "authorizationStateReady") {
                Hint("${added.size} channel${if (added.size == 1) "" else "s"} added · ${status.received} live messages handled")
            }
            Hint(when {
                readFailed -> "Waiting for the trading engine on this phone. Tap Refresh in a moment."
                !loaded -> "Checking whether your Telegram account is linked."
                paused -> "Telegram asked for a short wait until ${DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(Date(status.retryAfterMs))}."
                !status.running -> "Optional: link your own Telegram account to copy signals from private groups outside your ${BuildConfig.BRAND_NAME} cloud channels."
                status.authorization == "authorizationStateReady" && status.connection == "connectionStateReady" -> "Connected live. Pick any channel below and choose Ask me or Auto."
                status.authorization == "authorizationStateReady" -> "Signed in — finishing live connection…"
                else -> "Sign in with your phone number and the 5-digit code Telegram sends straight to this phone."
            })
            if (readFailed || status.running) {
                TextButton(enabled = !busy, onClick = { observation++ }) { Text("Refresh status") }
            }
        }

        val tdlibMissing = (requestDetail ?: status.error).orEmpty().let {
            it.contains("TDLib", ignoreCase = true) || it.contains("libtdjson", ignoreCase = true)
        }
        info?.let { Text("✓ $it", style = MaterialTheme.typography.bodyMedium, color = Palette.up) }
        requestError?.let { Text("▲ $it", style = MaterialTheme.typography.bodyMedium, color = WarnAmber) }
        if (requestError == null) status.error?.let {
            Text("▲ ${telegramProblem(it)}", style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
        }

        if (loaded && !readFailed && !status.running && !tdlibMissing) {
            WorkspaceCard {
                Text("Connect in 3 simple steps", style = MaterialTheme.typography.titleMedium)
                Hint("1. Tap Connect Telegram and enter your phone number.\n2. Copy the 5-digit code Telegram sends to your Telegram app on this phone (no second device or camera needed).\n3. Switch on any signal channel you want.")
                Button(
                    enabled = canAct,
                    onClick = {
                        usePhoneFromQr = false
                        action(com.golddesk.mobile.engine.TelegramResume.request(apiId, apiHash, BuildConfig.TELEGRAM_API_ID, BuildConfig.TELEGRAM_API_HASH))
                    },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text(if (busy) "Starting Telegram…" else "Connect Telegram") }
                TextButton(onClick = { setupStep = if (setupStep == 0) 1 else 0 }) {
                    Text(if (setupStep == 1) "Hide custom API keys" else "Advanced: custom Telegram API keys")
                }
            }
            if (setupStep == 1 || status.error?.contains("API credentials") == true) {
                WorkspaceCard {
                    Text("Custom Telegram API keys", style = MaterialTheme.typography.titleSmall)
                    Hint("Only needed if you want to use your own my.telegram.org developer app credentials.")
                    OutlinedTextField(apiId, { apiId = it.filter(Char::isDigit) }, label = { Text("API ID") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(apiHash, { apiHash = it.trim() }, label = { Text("API hash") },
                        visualTransformation = PasswordVisualTransformation(), singleLine = true, modifier = Modifier.fillMaxWidth())
                    TextButton(onClick = { uriHandler.openUri("https://my.telegram.org/apps") }) { Text("Open my.telegram.org/apps") }
                    ToggleRow("Remember API keys", "Stored encrypted on this phone only.", rememberApi) { rememberApi = it }
                    TextButton(onClick = { legacyStorage = !legacyStorage }) { Text("Existing storage password (optional)") }
                    if (legacyStorage) OutlinedTextField(storagePassword, { storagePassword = it }, label = { Text("Storage password") },
                        visualTransformation = PasswordVisualTransformation(), singleLine = true, modifier = Modifier.fillMaxWidth())
                    Button(enabled = canAct && apiId.toIntOrNull()?.let { it > 0 } == true && apiHash.matches(Regex("[0-9a-fA-F]{32}")) &&
                        (storagePassword.isEmpty() || storagePassword.length >= 16), onClick = {
                        prefs.telegramApiId = if (rememberApi) apiId else ""
                        prefs.telegramApiHash = if (rememberApi) apiHash else ""
                        usePhoneFromQr = false
                        storagePasswordUsed = storagePassword.isNotEmpty()
                        action(buildJsonObject {
                            put("action", "start"); put("api_id", apiId.toInt()); put("api_hash", apiHash)
                            if (storagePassword.isNotEmpty()) put("database_key", storagePassword)
                        })
                    }, modifier = Modifier.fillMaxWidth()) { Text("Save keys & connect") }
                    if (apiId.isNotEmpty() || apiHash.isNotEmpty()) {
                        TextButton(onClick = { prefs.telegramApiId = ""; prefs.telegramApiHash = ""; apiId = ""; apiHash = "" }) { Text("Clear saved keys") }
                    }
                }
            }
        }

        val step = telegramStep(status.authorization)
            ?: if (status.authorization == "authorizationStateWaitOtherDeviceConfirmation" && usePhoneFromQr) {
                telegramStep("authorizationStateWaitPhoneNumber")
            } else null

        if (loaded && !readFailed && status.running && step != null) {
            WorkspaceCard {
                Text(step.title, style = MaterialTheme.typography.titleMedium)
                Hint(step.help)
                OutlinedTextField(value, { value = it }, label = { Text(step.label) }, enabled = canAct,
                    visualTransformation = if (step.secret) PasswordVisualTransformation() else VisualTransformation.None,
                    keyboardOptions = KeyboardOptions(keyboardType = step.keyboard), singleLine = true, modifier = Modifier.fillMaxWidth())
                val phone = if (step.action == "phone") telegramPhone(value) { localToInternational(context, it) } else null
                Button(enabled = canAct && if (step.action == "phone") phone != null else step.valid(value), onClick = {
                    val cleaned = when (step.action) {
                        "code", "email_code" -> value.filter(Char::isDigit)
                        "password" -> value
                        "phone" -> phone.orEmpty()
                        else -> value.trim()
                    }
                    action(buildJsonObject { put("action", step.action); put("value", cleaned) })
                }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (busy || status.requestPending) "Waiting for Telegram…" else step.button) }
                if (status.authorization == "authorizationStateWaitPhoneNumber") {
                    TextButton(enabled = canAct, onClick = {
                        usePhoneFromQr = false
                        action(buildJsonObject { put("action", "qr") })
                    }) { Text("Or sign in by scanning a QR code from another device") }
                }
            }
        }
        status.qrLink?.let { link ->
            WorkspaceCard {
                Text("Scan from another device", style = MaterialTheme.typography.titleMedium)
                Hint("Open Telegram on a second phone or computer → Settings → Devices → Link Desktop Device, then scan this code.")
                TelegramQr(link)
                OutlinedButton(
                    enabled = canAct,
                    onClick = { usePhoneFromQr = true },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text("Use phone number & 5-digit code on this phone instead") }
            }
        }
        if (loaded && !readFailed && status.running && status.authorization == "authorizationStateReady") {
            val activeCount = addedModes.values.count { it != "off" }
            Hint("Signed in as ${status.userName ?: "Telegram user"}${status.userId?.let { " · ID $it" }.orEmpty()} · ${status.chats.size} chats loaded · $activeCount active")
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = onChannels, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Go to Channels") }
                OutlinedButton(
                    enabled = canAct,
                    onClick = { action(buildJsonObject { put("action", "chats") }) },
                    modifier = Modifier.heightIn(min = MinTap),
                ) { Text("Refresh chats") }
            }

            SectionTitle("Your Telegram channels & groups")
            OutlinedTextField(chatSearch, { chatSearch = it }, label = { Text("Search by name or chat ID") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                val filterChips = listOf(
                    "all" to "All (${status.chats.size})",
                    "added" to "Added (${added.size})",
                    "active" to "Active ($activeCount)",
                    "new" to "Not added",
                )
                for ((key, label) in filterChips) {
                    FilterChip(
                        selected = chatFilter == key,
                        onClick = { chatFilter = key },
                        label = { Text(label, maxLines = 1) },
                        modifier = Modifier.heightIn(min = MinTap),
                    )
                }
            }
            val matching = status.chats
                .filter { chat ->
                    val matchesSearch = chatSearch.isBlank() ||
                        chat.title.contains(chatSearch, ignoreCase = true) ||
                        chat.id.toString().contains(chatSearch.trim())
                    val mode = addedModes[chat.id]
                    val matchesFilter = when (chatFilter) {
                        "added" -> mode != null
                        "active" -> mode != null && mode != "off"
                        "new" -> mode == null
                        else -> true
                    }
                    matchesSearch && matchesFilter
                }
                .sortedWith(compareBy<com.golddesk.mobile.data.TelegramChat>({ addedModes[it.id] == null }, { addedModes[it.id] == "off" }, { it.title.lowercase() }))
            val shown = matching.take(MOST_CHATS)
            if (shown.isEmpty()) {
                Hint(
                    when {
                        chatSearch.isNotBlank() -> "No channel matches \"$chatSearch\"."
                        chatFilter == "active" -> "No Telegram channels are on Ask me or Auto yet."
                        chatFilter == "added" -> "No personal Telegram channels added yet."
                        else -> "No channels loaded yet. Tap Refresh chats above."
                    },
                )
            }
            for (chat in shown) {
                val existingMode = addedModes[chat.id]
                Row(Modifier.fillMaxWidth().heightIn(min = MinTap), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(chat.title, style = MaterialTheme.typography.bodyMedium)
                        Text("ID ${chat.id}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (existingMode != null) {
                        OutlinedButton(
                            enabled = !addingChat,
                            onClick = { pickingModeFor = chat },
                            modifier = Modifier.heightIn(min = 38.dp),
                        ) {
                            Text(
                                "✓ " + modeLabel(existingMode),
                                color = if (existingMode == "off") MaterialTheme.colorScheme.onSurfaceVariant else Palette.up,
                            )
                        }
                    } else {
                        Button(
                            enabled = !addingChat,
                            onClick = { pickingModeFor = chat },
                            modifier = Modifier.heightIn(min = 38.dp),
                        ) { Text("Add") }
                    }
                }
            }
            if (matching.size > shown.size) Hint("Showing ${shown.size} of ${matching.size}. Search by name to find the rest.")
            Hint("Tap Add (or any added channel's badge) to set Ask me, Auto, or Off right away.")

            TextButton(onClick = { parserOpen = !parserOpen }) {
                Text(if (parserOpen) "Hide signal message tester" else "Test a message from your channel")
            }
            if (parserOpen) {
                WorkspaceCard {
                    Text("Offline signal preview", style = MaterialTheme.typography.titleSmall)
                    Hint("Paste a sample post from any Telegram channel to check how it reads before turning Auto on. Nothing is sent to your broker.")
                    OutlinedTextField(
                        value = parserSample,
                        onValueChange = { parserSample = it },
                        label = { Text("Sample Telegram message") },
                        placeholder = { Text("e.g. XAUUSD BUY 3510-3514 SL 3504 TP1 3520") },
                        minLines = 2,
                        maxLines = 5,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (parserSample.isNotBlank()) {
                        val preview = remember(parserSample) { com.golddesk.mobile.data.TelegramSignalPreview.parse(parserSample) }
                        val toneColor = when (preview.kind) {
                            "entry" -> Palette.up
                            "management" -> MaterialTheme.colorScheme.primary
                            else -> MaterialTheme.colorScheme.onSurfaceVariant
                        }
                        Text(preview.summary, style = MaterialTheme.typography.titleSmall, color = toneColor)
                        Text(preview.detail, style = MaterialTheme.typography.bodySmall)
                        for (w in preview.warnings) {
                            Text("▲ $w", style = MaterialTheme.typography.bodySmall, color = WarnAmber)
                        }
                    }
                }
            }
        }
        if (loaded && !readFailed && status.running && step == null && status.authorization != "authorizationStateReady") {
            Hint(when (status.authorization) {
                "authorizationStateWaitOtherDeviceConfirmation" -> "Confirm this connection in Telegram using the link or QR code above."
                "starting", "authorizationStateWaitTdlibParameters" -> "Preparing Telegram. This page will update when it needs your phone number."
                "authorizationStateClosing", "authorizationStateClosed", "authorizationStateLoggingOut" -> "Closing the connection. Wait for it to finish before starting again."
                "authorizationStateWaitRegistration" -> "This sign-in needs a Telegram account to be created first. Finish registration in the official Telegram app, then return here."
                else -> "Telegram needs a sign-in step this version of ${BuildConfig.BRAND_NAME} doesn't support. Check the official Telegram app and ask your installer for an updated build."
            })
        }
        if (status.running) {
            TextButton(enabled = !busy, onClick = { confirmStop = true }) { Text("Disconnect Telegram") }
        }
        TextButton(onClick = { details = !details }) { Text(if (details) "Hide connection details" else "Connection details & help") }
        if (details) {
            Hint("Checking status only reads your desk's saved connection status. It does not send another login code or restart Telegram.")
            Hint("Messages handled: ${status.received}\nOlder messages skipped: ${status.historical}\nUnsupported updates skipped: ${status.unsupported}")
            Hint("For your installer: ${status.authorization} · ${status.connection.ifBlank { "No network status" }}")
            status.error?.let { Hint(it) }
            requestDetail?.let { Hint(it) }
            Hint("Can't sign in? Check the official Telegram app. If Telegram asks you to wait, let that time pass. A failed connection alone does not tell us that an account is banned.")
        }
    }
    pickingModeFor?.let { chat ->
        val currentMode = addedModes[chat.id]
        ModalBottomSheet(
            onDismissRequest = { pickingModeFor = null },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        ) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl),
                verticalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Text(if (currentMode == null) "Add ${chat.title}" else chat.title, style = MaterialTheme.typography.headlineSmall)
                Hint("Choose how signals from this channel should be handled. You can change this anytime under Channels.")
                fun pick(mode: String) {
                    pickingModeFor = null
                    addingChat = true
                    info = null; requestError = null
                    scope.launch {
                        runCatching {
                            if (currentMode == null) session.client.addTelegramChannel(chat)
                            session.client.setChannelMode(chat.id, mode)
                        }
                            .onSuccess { settings ->
                                addedModes = settings.signalChannels.associate { it.id to it.mode }
                                info = "${chat.title}: ${modeLabel(mode)}"
                                onChannelAdded()
                            }
                            .onFailure { requestError = it.message ?: "Could not update that channel. Try again." }
                        addingChat = false
                    }
                }
                Button(onClick = { pick("notify") }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                    Text("Ask me · confirm each trade (default)")
                }
                OutlinedButton(onClick = { pick("auto") }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                    Text("Auto · trade automatically when armed")
                }
                OutlinedButton(onClick = { pick("off") }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                    Text("Off · watch and log only")
                }
                if (currentMode != null) {
                    TextButton(
                        onClick = { pickingModeFor = null; onChannels() },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) { Text("Open channel trading rules →") }
                }
                TextButton(onClick = { pickingModeFor = null }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                    Text("Cancel")
                }
            }
        }
    }
    if (confirmStop) {
        AlertDialog(onDismissRequest = { confirmStop = false }, title = { Text("Disconnect Telegram?") },
            text = { Text("This stops this Telegram reader. Open trades and channel settings stay as they are. Your saved Telegram session is kept for next time.") },
            confirmButton = { TextButton(enabled = !busy && !readFailed, onClick = {
                confirmStop = false
                // Disconnected on purpose: it stays so until Connect is tapped again.
                prefs.setTelegramLinked(prefs.connection.storageKey, false)
                action(buildJsonObject { put("action", "stop") })
            }) { Text("Disconnect") } },
            dismissButton = { TextButton(onClick = { confirmStop = false }) { Text("Keep connected") } })
    }
}

private const val MOST_CHATS = 40

/**
 * The phone number as Telegram needs it, or null while it is not one yet: "+44 7700 900123"
 * and "0044…" as they are, and a number typed as it is dialled at home ("07700 900123")
 * through [local]. The button used to stay grey for those without saying why.
 */
internal fun telegramPhone(typed: String, local: (String) -> String?): String? {
    val compact = typed.filterNot { it.isWhitespace() || it in "()-." }
    val number = when {
        compact.startsWith("+") -> compact
        compact.startsWith("00") -> "+" + compact.drop(2)
        compact.length >= 7 && compact.all(Char::isDigit) -> local(compact) ?: return null
        else -> return null
    }
    return number.takeIf { it.matches(Regex("\\+[1-9][0-9]{6,14}")) }
}

/** A home-dialled number with this phone's country code, or null when Android does not know it. */
private fun localToInternational(context: android.content.Context, digits: String): String? {
    val sim = context.getSystemService(android.telephony.TelephonyManager::class.java)
    val country = listOfNotNull(sim?.simCountryIso, sim?.networkCountryIso, java.util.Locale.getDefault().country).firstOrNull { it.isNotBlank() } ?: return null
    return android.telephony.PhoneNumberUtils.formatNumberToE164(digits, country.uppercase())
}

/** 2 connected, 1 on the way or waiting for you, 0 not connected or unreadable: the status dot's colour. */
internal fun telegramTone(loaded: Boolean, readFailed: Boolean, paused: Boolean, status: TelegramStatus): Int = when {
    readFailed || !loaded -> if (readFailed) 0 else 1
    paused -> 1
    !status.running -> 0
    status.authorization == "authorizationStateReady" && status.connection == "connectionStateReady" -> 2
    else -> 1
}

/** A channel's mode as the Channels page names it. */
internal fun channelModeWords(mode: String): String = when (mode) {
    "auto" -> "on Auto"
    "ask" -> "on Ask"
    "manual" -> "by hand"
    else -> "off for now"
}

internal fun telegramTitle(status: TelegramStatus): String = when {
    !status.running -> "Not connected"
    status.authorization == "authorizationStateReady" -> if (status.connection == "connectionStateReady") "Connected" else "Signed in · waiting for connection"
    status.authorization == "authorizationStateWaitOtherDeviceConfirmation" -> "Confirm in Telegram"
    status.authorization == "authorizationStateWaitPhoneNumber" -> "Enter your phone number"
    status.authorization == "authorizationStateWaitCode" -> "Check for your sign-in code"
    status.authorization == "authorizationStateWaitPassword" -> "Enter your two-step password"
    status.authorization == "authorizationStateWaitEmailAddress" -> "Telegram needs your email"
    status.authorization == "authorizationStateWaitEmailCode" -> "Check your email for a code"
    status.authorization in setOf("authorizationStateClosing", "authorizationStateClosed", "authorizationStateLoggingOut") -> "Disconnecting…"
    status.authorization in setOf("starting", "authorizationStateWaitTdlibParameters") -> "Connecting…"
    else -> "Another sign-in step is needed"
}

internal fun telegramProblem(detail: String): String = when {
    detail.contains("API credentials") -> "Enter your Telegram API ID and hash in Telegram API settings below."
    detail.contains("engine token") -> "Your desk needs secure pairing before Telegram can connect. Ask your installer to finish pairing this app with the desk."
    detail.contains("TDLib", ignoreCase = true) || detail.contains("libtdjson", ignoreCase = true) -> "The Telegram component is missing or couldn't load. Ask your installer for a build with native Telegram included. Re-entering your login details won't fix this."
    detail.contains("storage is not configured") -> "Telegram storage hasn't been set up on your desk. Your installer needs to complete setup first."
    detail.contains("wait", ignoreCase = true) || detail.contains("429") -> "Telegram sign-in is paused. Check the wait time above before trying again."
    detail.contains("pending", ignoreCase = true) -> "Telegram is still handling the last request. Wait for the connection status to update."
    detail.contains("401") || detail.contains("406") -> "Telegram did not accept this sign-in. Check your account in the official Telegram app before trying again."
    detail.contains("400") -> "Telegram couldn't accept those details. Check the current sign-in step and your details, then try again."
    else -> "Telegram couldn't complete that step. Check the connection status and open Connection details & help for more information."
}

private data class TelegramStep(val action: String, val title: String, val help: String, val label: String,
    val button: String, val keyboard: KeyboardType, val secret: Boolean = false) {
    fun valid(value: String): Boolean = when (action) {
        "email" -> value.trim().contains('@') && !value.any(Char::isWhitespace)
        else -> value.isNotBlank()
    }
}

private fun telegramStep(state: String): TelegramStep? = when (state) {
    "authorizationStateWaitPhoneNumber" -> TelegramStep("phone", "Step 1 · Your phone number", "Enter the phone number on your Telegram account (e.g. 07700 900123 or +44 7700 900123). Telegram will send a 5-digit code straight to your Telegram app on this phone.", "Phone number", "Send 5-digit code", KeyboardType.Phone)
    "authorizationStateWaitCode" -> TelegramStep("code", "Step 2 · Enter the 5-digit code", "Open the Telegram notification or message from Telegram on this phone and type the 5-digit code below.", "5-digit Telegram code", "Confirm code", KeyboardType.Number, false)
    "authorizationStateWaitPassword" -> TelegramStep("password", "Step 3 · Two-step password", "Enter the two-step verification password you set in Telegram.", "Telegram password", "Sign in", KeyboardType.Password, true)
    "authorizationStateWaitEmailAddress" -> TelegramStep("email", "Sign in · Your email", "Telegram is asking for an email address for this sign-in. Use an address you can access now.", "Email address", "Continue with email", KeyboardType.Email)
    "authorizationStateWaitEmailCode" -> TelegramStep("email_code", "Sign in · Email code", "Open your email and enter the code from Telegram. Check your spam folder if it hasn't arrived.", "Email code", "Confirm email code", KeyboardType.Number, false)
    else -> null
}
