package com.golddesk.mobile.ui

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.BrokerProfile
import com.golddesk.mobile.hub.BrokerProfileImport
import com.golddesk.mobile.hub.BrokerProfiles
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubCapabilities
import com.golddesk.mobile.hub.HubJson
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.Operations
import com.golddesk.mobile.hub.Platform
import com.golddesk.mobile.hub.PlatformBrand
import com.golddesk.mobile.hub.PlatformChannel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private val whenFormat = SimpleDateFormat("d MMM yyyy, HH:mm", Locale.UK)
private fun shownTime(ms: Long?): String = ms?.let { whenFormat.format(Date(it)) } ?: "never"
private fun staffError(e: Throwable): String = HubWords.error(e, BuildConfig.BRAND_NAME)

/** Reads a picked file, refusing anything over [max] bytes without reading the rest. */
internal fun readPickedFile(context: Context, uri: Uri, max: Int): ByteArray {
    val stream = context.contentResolver.openInputStream(uri) ?: error("Cannot open this file")
    return stream.use { input ->
        val out = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(8192)
        while (out.size() <= max) {
            val n = input.read(buffer, 0, minOf(buffer.size, max + 1 - out.size()))
            if (n < 0) break
            out.write(buffer, 0, n)
        }
        if (out.size() > max) error("This file is too large (more than ${max / 1024} KB).")
        out.toByteArray()
    }
}

/** The picked file's name as the phone shows it, for the review. */
internal fun pickedFileName(context: Context, uri: Uri): String = runCatching {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(0) else null
    }
}.getOrNull()?.takeIf { it.isNotBlank() } ?: "the chosen file"

@Composable
private fun Problem(text: String?) {
    text?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
}

@Composable
private fun WideButton(label: String, enabled: Boolean = true, onClick: () -> Unit) {
    Button(onClick = onClick, enabled = enabled, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(label) }
}

@Composable
private fun WideOutlined(label: String, enabled: Boolean = true, onClick: () -> Unit) {
    OutlinedButton(onClick = onClick, enabled = enabled, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(label) }
}

/** A change waiting for its review: what will happen, the button that does it, and whether it cannot be taken back. */
private class PendingChange(val title: String, val body: String, val confirm: String, val destructive: Boolean, val work: suspend () -> String)

/** Two to four exclusive choices: a full-width segmented switch, the selected one ticked as well as filled. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun <T> Segmented(options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        options.forEachIndexed { i, (value, label) ->
            SegmentedButton(selected = value == selected, onClick = { onSelect(value) }, shape = SegmentedButtonDefaults.itemShape(i, options.size),
                modifier = Modifier.heightIn(min = MinTap)) { Text(label, maxLines = 1) }
        }
    }
}

/** A review before a change: what will happen, then one button that does it. */
@Composable
internal fun ReviewDialog(title: String, body: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(body) },
        confirmButton = { TextButton(onClick = onConfirm, modifier = Modifier.heightIn(min = MinTap)) { Text(confirm) } },
        dismissButton = { TextButton(onClick = onDismiss, modifier = Modifier.heightIn(min = MinTap)) { Text("Cancel") } },
    )
}

// ---- service health & super-admin monitoring -------------------------------

private data class TelemetrySnap(
    val enabled: Boolean,
    val endpoint: String,
    val service: String,
    val sentBatches: Long,
    val sentSpans: Long,
    val failedBatches: Long,
    val lastError: String?,
)

private data class PlatformAuditItem(
    val id: Long,
    val tenantId: String,
    val atMs: Long,
    val action: String,
    val target: String,
)

private data class DiagAccountSnap(
    val id: Long,
    val tenantId: String,
    val userName: String,
    val userEmail: String,
    val login: Long,
    val server: String,
    val sessionState: String,
    val lastDevice: String,
    val leaseLive: Boolean,
    val dropsWindow: Long,
    val loginErrorsWindow: Long,
    val diagnosis: String,
)

private data class DiagIncidentSnap(
    val id: Long,
    val tenantId: String,
    val userName: String,
    val account: Long,
    val deviceModel: String,
    val atMs: Long,
    val category: String,
    val message: String,
)

private data class DiagnosticsSnap(
    val revokedSessions: Long,
    val activeLeases: Long,
    val mt5LoginErrors: Long,
    val brokerDisconnects: Long,
    val orderRefusals: Long,
    val accounts: List<DiagAccountSnap>,
    val incidents: List<DiagIncidentSnap>,
)

private fun parseDiagnosticsSnap(raw: String): DiagnosticsSnap? = runCatching {
    val root = HubJson.parseToJsonElement(raw).jsonObject
    val sum = root["summary"]?.jsonObject ?: return null
    val accounts = root["accounts"]?.jsonArray.orEmpty().mapNotNull { el ->
        val o = el.jsonObject
        val id = o["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
        DiagAccountSnap(
            id = id,
            tenantId = o["tenant_id"]?.jsonPrimitive?.content.orEmpty(),
            userName = o["user_name"]?.jsonPrimitive?.content.orEmpty(),
            userEmail = o["user_email"]?.jsonPrimitive?.content.orEmpty(),
            login = o["login"]?.jsonPrimitive?.longOrNull ?: 0L,
            server = o["server"]?.jsonPrimitive?.content.orEmpty(),
            sessionState = o["session_state"]?.jsonPrimitive?.content.orEmpty(),
            lastDevice = o["last_device"]?.jsonPrimitive?.content.orEmpty(),
            leaseLive = o["lease_live"]?.jsonPrimitive?.booleanOrNull == true,
            dropsWindow = o["drops_window"]?.jsonPrimitive?.longOrNull ?: 0L,
            loginErrorsWindow = o["login_errors_window"]?.jsonPrimitive?.longOrNull ?: 0L,
            diagnosis = o["diagnosis"]?.jsonPrimitive?.content.orEmpty(),
        )
    }
    val incidents = root["incidents"]?.jsonArray.orEmpty().mapNotNull { el ->
        val o = el.jsonObject
        val id = o["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
        DiagIncidentSnap(
            id = id,
            tenantId = o["tenant_id"]?.jsonPrimitive?.content.orEmpty(),
            userName = o["user_name"]?.jsonPrimitive?.content.orEmpty(),
            account = o["account"]?.jsonPrimitive?.longOrNull ?: 0L,
            deviceModel = o["device_model"]?.jsonPrimitive?.content.orEmpty(),
            atMs = o["at_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
            category = o["category"]?.jsonPrimitive?.content.orEmpty(),
            message = o["message"]?.jsonPrimitive?.content.orEmpty(),
        )
    }
    DiagnosticsSnap(
        revokedSessions = sum["revoked_sessions"]?.jsonPrimitive?.longOrNull ?: 0L,
        activeLeases = sum["active_leases"]?.jsonPrimitive?.longOrNull ?: 0L,
        mt5LoginErrors = sum["mt5_login_errors"]?.jsonPrimitive?.longOrNull ?: 0L,
        brokerDisconnects = sum["broker_disconnects"]?.jsonPrimitive?.longOrNull ?: 0L,
        orderRefusals = sum["order_refusals"]?.jsonPrimitive?.longOrNull ?: 0L,
        accounts = accounts,
        incidents = incidents,
    )
}.getOrNull()

private fun parseTelemetrySnap(raw: String): TelemetrySnap? = runCatching {
    val o = HubJson.parseToJsonElement(raw).jsonObject
    TelemetrySnap(
        enabled = o["enabled"]?.jsonPrimitive?.booleanOrNull == true,
        endpoint = o["endpoint"]?.jsonPrimitive?.content.orEmpty(),
        service = o["service"]?.jsonPrimitive?.content.orEmpty().ifBlank { "gd-hub" },
        sentBatches = o["sent_batches"]?.jsonPrimitive?.longOrNull ?: 0L,
        sentSpans = o["sent_spans"]?.jsonPrimitive?.longOrNull ?: 0L,
        failedBatches = o["failed_batches"]?.jsonPrimitive?.longOrNull ?: 0L,
        lastError = o["last_error"]?.let { if (it is kotlinx.serialization.json.JsonNull) null else it.jsonPrimitive.content },
    )
}.getOrNull()

private fun parsePlatformAudit(raw: String): List<PlatformAuditItem> = runCatching {
    val arr = HubJson.parseToJsonElement(raw).jsonObject["audit"]?.jsonArray ?: return emptyList()
    arr.mapNotNull { el ->
        val o = el.jsonObject
        val id = o["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
        PlatformAuditItem(
            id = id,
            tenantId = o["tenant_id"]?.jsonPrimitive?.content.orEmpty(),
            atMs = o["at_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
            action = o["action"]?.jsonPrimitive?.content.orEmpty(),
            target = o["target"]?.jsonPrimitive?.content.orEmpty(),
        )
    }
}.getOrDefault(emptyList())

@Composable
internal fun HealthSection(hub: HubSession) {
    val context = LocalContext.current
    var hours by remember { mutableIntStateOf(24) }
    var round by remember { mutableIntStateOf(0) }
    var report by remember { mutableStateOf<com.golddesk.mobile.hub.OperationsReport?>(null) }
    var telemetry by remember { mutableStateOf<TelemetrySnap?>(null) }
    var brands by remember { mutableStateOf<List<PlatformBrand>>(emptyList()) }
    var channels by remember { mutableStateOf<List<PlatformChannel>>(emptyList()) }
    var audit by remember { mutableStateOf<List<PlatformAuditItem>>(emptyList()) }
    var diagnostics by remember { mutableStateOf<DiagnosticsSnap?>(null) }
    var diagQuery by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(true) }
    LaunchedEffect(hours, round) {
        while (true) {
            loading = true
            runCatching { Operations.parse(hub.client.operationsJson(hours), hours) }
                .onSuccess { report = it; error = null }
                .onFailure { error = staffError(it) }
            runCatching { parseTelemetrySnap(hub.client.telemetryStatusJson()) }
                .onSuccess { if (it != null) telemetry = it }
            runCatching { Platform.brands(hub.client.platformBrands()) }
                .onSuccess { brands = it }
            runCatching { Platform.channels(hub.client.platformChannels()) }
                .onSuccess { channels = it }
            runCatching { parsePlatformAudit(hub.client.platformAuditJson(15)) }
                .onSuccess { audit = it }
            runCatching { parseDiagnosticsSnap(hub.client.platformDiagnosticsJson(hours = hours, limit = 40)) }
                .onSuccess { if (it != null) diagnostics = it }
            loading = false
            delay(10_000)
        }
    }
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text("Platform monitoring", style = MaterialTheme.typography.headlineMedium)
        Hint("Live OVH service heartbeats, OpenTelemetry collector, fleet status, latency, and cross-brand audit. Auto-refreshes every 10s.")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            OutlinedButton(
                onClick = {
                    runCatching {
                        context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(com.golddesk.mobile.hub.HubRuntime.hubUrl(context) + "/monitor")))
                    }
                },
                modifier = Modifier.weight(1f).heightIn(min = MinTap),
            ) { Text("Web dashboard") }
            OutlinedButton(
                onClick = {
                    runCatching {
                        context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(com.golddesk.mobile.hub.HubRuntime.hubUrl(context) + "/telemetry/")))
                    }
                },
                modifier = Modifier.weight(1f).heightIn(min = MinTap),
            ) { Text("Jaeger traces") }
        }
        Problem(error)
        val r = report
        when {
            r == null && error == null -> Hint("Loading live platform telemetry…")
            r != null -> {
                Text(r.headline(), style = MaterialTheme.typography.titleMedium)
                AdminRow("● gd-hub · running", "Primary API & web hub responding")
                for (s in r.services) {
                    AdminRow(
                        (if (s.up) "● " else "◆ ") + s.service + if (s.up) " · running" else " · down",
                        listOfNotNull(s.detail.takeIf { it.isNotBlank() }, "Last seen ${shownTime(s.seenMs)}",
                            s.downSinceMs?.takeIf { !s.up }?.let { "down since ${shownTime(it)}" }).joinToString(" · "),
                    )
                }
            }
        }
        telemetry?.let { tel ->
            SectionTitle("OpenTelemetry collector")
            AdminRow(
                (if (tel.enabled && tel.failedBatches == 0L) "● " else "◆ ") + "gd-otel (${tel.service})",
                listOfNotNull(
                    if (tel.enabled) "${tel.sentSpans} spans · ${tel.sentBatches} batches · ${tel.failedBatches} failed" else "Exporter disabled",
                    tel.lastError?.takeIf { it.isNotBlank() },
                ).joinToString(" · "),
            )
        }
        diagnostics?.let { diag ->
            SectionTitle("MT5 connections & disconnects")
            Hint(
                "${diag.mt5LoginErrors} login errors · ${diag.brokerDisconnects} drops · " +
                    "${diag.revokedSessions} revoked sessions · ${diag.activeLeases} live leases (${Operations.windowWords(hours)})",
            )
            OutlinedTextField(
                value = diagQuery,
                onValueChange = { diagQuery = it },
                label = { Text("Search user, brand, MT5 login or error") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            val q = diagQuery.trim()
            val shownAccounts = diag.accounts.filter { a ->
                q.isBlank() ||
                    a.userName.contains(q, true) ||
                    a.userEmail.contains(q, true) ||
                    a.tenantId.contains(q, true) ||
                    a.login.toString().contains(q) ||
                    a.server.contains(q, true) ||
                    a.diagnosis.contains(q, true)
            }
            for (a in shownAccounts.take(12)) {
                val badge = when {
                    a.sessionState == "revoked" -> "◆ Session revoked"
                    a.loginErrorsWindow > 0 -> "◆ ${a.loginErrorsWindow} login errors"
                    a.leaseLive -> "● In use now"
                    else -> "● ${a.sessionState.replaceFirstChar { it.uppercase() }}"
                }
                AdminRow(
                    "$badge · ${a.userName.ifBlank { a.userEmail }} (${a.tenantId})",
                    listOfNotNull(
                        "MT5 ${a.login} · ${a.server}",
                        a.diagnosis,
                        a.lastDevice.takeIf { it.isNotBlank() }?.let { "Device: $it" },
                        if (a.dropsWindow > 0) "${a.dropsWindow} drops/${hours}h" else null,
                    ).joinToString(" · "),
                )
            }
            val shownIncidents = diag.incidents.filter { inc ->
                q.isBlank() ||
                    inc.userName.contains(q, true) ||
                    inc.tenantId.contains(q, true) ||
                    inc.account.toString().contains(q) ||
                    inc.category.contains(q, true) ||
                    inc.message.contains(q, true)
            }
            if (shownIncidents.isNotEmpty()) {
                SectionTitle("Recent disconnects & failures")
                for (inc in shownIncidents.take(15)) {
                    AdminRow(
                        "${inc.category.replace('_', ' ').uppercase()} · ${inc.userName.ifBlank { inc.tenantId }}",
                        listOfNotNull(
                            shownTime(inc.atMs),
                            if (inc.account > 0) "MT5 ${inc.account}" else null,
                            inc.deviceModel.takeIf { it.isNotBlank() },
                            inc.message.take(140),
                        ).joinToString(" · "),
                    )
                }
            }
        }
        if (brands.isNotEmpty()) {
            SectionTitle("Brands & channels")
            val activeCh = channels.count { it.enabled }
            Hint("${brands.size} brand${if (brands.size == 1) "" else "s"} · $activeCh / ${channels.size} channels active")
            for (b in brands) {
                AdminRow(
                    "${b.name} (${b.id})",
                    listOfNotNull(
                        if (b.status == "active") "● Active" else "◆ ${b.status}",
                        if (b.platform) "Platform owner" else null,
                        "${b.offers.size} channel${if (b.offers.size == 1) "" else "s"} offered",
                    ).joinToString(" · "),
                )
            }
        }
        SectionTitle("Speed & latency")
        Segmented(Operations.WINDOWS.map { it to Operations.windowWords(it) }, hours) { hours = it }
        r?.let { rep ->
            if (rep.summaries.isEmpty()) Hint("No timings in the last ${Operations.windowWords(hours)}.")
            for (s in rep.summaries) {
                AdminRow("${s.kind} · ${s.who.takeIf { it.isNotBlank() && it != "all" } ?: "everyone"}",
                    "p50 ${s.medianMs.toLong()} ms · p95 ${s.p95Ms.toLong()} ms · max ${s.maxMs.toLong()} ms · ${s.count} samples")
            }
        }
        if (audit.isNotEmpty()) {
            SectionTitle("Recent platform audit")
            for (row in audit.take(12)) {
                AdminRow(
                    "${row.action.replace('.', ' ')} · ${row.tenantId}",
                    "${shownTime(row.atMs)} · ${row.target}",
                )
            }
        }
        WideOutlined(if (loading) "Refreshing…" else "Refresh now", enabled = !loading) { round++ }
    }
}

// ---- broker profiles -----------------------------------------------------------

@Composable
internal fun ProfilesSection(hub: HubSession, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf("") }
    var round by remember { mutableIntStateOf(0) }
    val (profiles, loadError, reload) = rememberLoad(round) { BrokerProfiles.list(hub.client.brokerProfilesJson()) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var importing by remember { mutableStateOf<Pair<BrokerProfileImport, String>?>(null) }
    var removing by remember { mutableStateOf<BrokerProfile?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        error = null
        runCatching { BrokerProfiles.read(readPickedFile(context, uri, BrokerProfiles.MAX_BYTES)) }
            .onSuccess { p -> importing = p to BrokerProfiles.expected(profiles.orEmpty(), p.server) }
            .onFailure { error = it.message ?: "This file could not be read." }
    }
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text("Broker profiles", style = MaterialTheme.typography.headlineMedium)
        Hint("The connection details the MT5 emulator needs for each broker server. Members' phones fetch them from here when they add an account.")
        Problem(error ?: loadError)
        WideButton(if (busy) "Working…" else "Import a profile file", enabled = !busy && profiles != null) {
            picker.launch(arrayOf("application/json", "text/plain", "application/octet-stream"))
        }
        Hint("Choose the profile your desk exported. No account login or password is sent; only the server's connection details.")
        OutlinedTextField(query, { query = it }, label = { Text("Search server or broker") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        val shown = profiles.orEmpty().filter { query.isBlank() || it.server.contains(query.trim(), true) || it.broker.contains(query.trim(), true) }
        when {
            profiles == null && loadError == null -> Hint("Loading profiles…")
            profiles?.isEmpty() == true -> Hint("No broker profiles yet. Members can only use the MT5 emulator on servers listed here.")
            profiles != null && shown.isEmpty() -> Hint("No profile matches.")
        }
        for (p in shown) {
            AdminRow(p.server, "${p.broker.ifBlank { "Broker not named" }} · updated ${shownTime(p.updatedMs)}",
                trailing = { TextButton(onClick = { removing = p }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove…") } })
        }
    }
    importing?.let { (p, expected) ->
        ReviewDialog(
            title = if (expected == "absent") "Add ${p.server}?" else "Replace ${p.server}?",
            body = (if (expected == "absent") "Adds the connection details for ${p.server}" else "Replaces the connection details for ${p.server} saved on ${shownTime(expected.toLongOrNull())}") +
                (p.broker.takeIf { it.isNotBlank() }?.let { " ($it)" } ?: "") + ". Members adding an account on this server use it from now on.",
            confirm = if (expected == "absent") "Add profile" else "Replace profile",
            onConfirm = {
                importing = null; busy = true; error = null
                scope.launch {
                    runCatching {
                        val o = HubJson.parseToJsonElement(hub.client.importBrokerProfile(p.payload(), expected)).jsonObject
                        val server = (o["server"] as? kotlinx.serialization.json.JsonPrimitive)?.content
                        check(server == p.server) { "The hub saved a different server. Refresh the list." }
                    }.onSuccess { onInfo("Saved ${p.server}") }
                        .onFailure { error = staffError(it) + " Refresh the list to see what is saved before trying again." }
                    busy = false; round++; reload()
                }
            },
            onDismiss = { importing = null },
        )
    }
    removing?.let { p ->
        DestructiveConfirmSheet(
            title = "Remove ${p.server}?",
            body = "New accounts on ${p.server} can no longer use the MT5 emulator until a profile is added again. Accounts already on phones keep working.",
            confirm = "Remove ${p.server}",
            onConfirm = {
                removing = null; busy = true; error = null
                scope.launch {
                    runCatching { hub.client.deleteBrokerProfile(p.server, p.updatedMs.toString()) }
                        .onSuccess { onInfo("Removed ${p.server}") }
                        .onFailure { error = staffError(it) + " Refresh the list before trying again." }
                    busy = false; round++; reload()
                }
            },
            onDismiss = { removing = null },
        )
    }
}

// ---- platform brands ---------------------------------------------------------

@Composable
internal fun PlatformBrandsSection(hub: HubSession, canOfferChannels: Boolean, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    val (brands, loadError, reload) = rememberLoad(round) { Platform.brands(hub.client.platformBrands()) }
    val (channels) = rememberLoad(canOfferChannels) { if (canOfferChannels) runCatching { Platform.channels(hub.client.platformChannels()) }.getOrNull() else null }
    var openId by remember { mutableStateOf<String?>(null) }
    var creating by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf<PendingChange?>(null) }
    var password by remember { mutableStateOf<Pair<String, String>?>(null) }
    BackHandler(enabled = openId != null || creating) { openId = null; creating = false }

    fun act(done: String, work: suspend () -> Unit) {
        busy = true; error = null
        scope.launch {
            runCatching { work() }.onSuccess { onInfo(done) }.onFailure { error = staffError(it) + " Refresh before trying again; it was not sent twice." }
            busy = false; round++; reload()
        }
    }

    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Problem(error ?: loadError)
        password?.let { (email, pw) ->
            SecretOnScreen()
            SectionTitle("Give this password to $email once")
            Text(pw, style = MaterialTheme.typography.titleLarge)
            Hint("It works once: the first time they sign in, they must choose their own before anything else. It is not shown again.")
            WideOutlined("Done") { password = null }
        }
        val brand = brands?.firstOrNull { it.id == openId }
        when {
            creating -> NewBrandForm(busy, onCancel = { creating = false }) { id, name, accent ->
                val body = runCatching { Platform.newBrandBody(id, name, accent) }.getOrElse { error = it.message; return@NewBrandForm }
                pending = PendingChange("Create $name ($id)?", "Creates the brand with its four built-in roles. Add its first user next.", "Create $name", false,
                    suspend { hub.client.changePlatformBrand(null, body) })
                creating = false
            }
            brand != null -> BrandDetail(brand, channels, busy,
                onStatus = { status ->
                    val body = Platform.statusBody(status)
                    val suspending = status == "suspended"
                    pending = PendingChange(if (suspending) "Suspend ${brand.name}?" else "Reactivate ${brand.name}?",
                        if (suspending) "Its members are signed out and cannot sign in, and its signals stop, until it is reactivated." else "Its members can sign in again and get their signals.",
                        if (suspending) "Suspend ${brand.name}" else "Reactivate ${brand.name}", suspending,
                        suspend { hub.client.changePlatformBrand(brand.id, body) })
                },
                onUser = { email, name, role ->
                    val body = runCatching { Platform.firstUserBody(email, name, role) }.getOrElse { error = it.message; return@BrandDetail }
                    act("User added") {
                        val o = HubJson.parseToJsonElement(hub.client.createPlatformBrandUser(brand.id, body)).jsonObject
                        val pw = (o["temporary_password"] as? kotlinx.serialization.json.JsonPrimitive)?.content
                        password = email.trim().lowercase() to (pw ?: error("The hub did not return a password; check the user in the brand's admin."))
                    }
                },
                onOffer = { channelId, label ->
                    val body = runCatching { Platform.offerBody(label) }.getOrElse { error = it.message; return@BrandDetail }
                    pending = PendingChange("Offer channel $channelId to ${brand.name}?",
                        "Only members ${brand.name} grants it to get it.",
                        "Offer the channel", false,
                        suspend { hub.client.changePlatformChannelOffer(brand.id, channelId, body) })
                },
                onWithdraw = { offer ->
                    val channelName = offer.label.ifBlank { offer.name }
                    pending = PendingChange("Withdraw $channelName from ${brand.name}?",
                        "${brand.name}'s members stop getting it, and every grant ${brand.name} made for it goes too.",
                        "Withdraw $channelName from ${brand.name}", true,
                        suspend { hub.client.changePlatformChannelOffer(brand.id, offer.channelId, "") })
                },
                onBack = { openId = null })
            else -> {
                Text("Platform brands", style = MaterialTheme.typography.headlineMedium)
                Hint("Every brand on the platform, its status and the channels it is offered.")
                WideButton("Create a brand", enabled = !busy) { creating = true }
                if (brands == null && loadError == null) Hint("Loading brands…")
                for (b in brands.orEmpty()) {
                    AdminRow("${b.name} · ${b.id}", listOfNotNull(if (b.status == "active") "Active" else "▲ Suspended", if (b.platform) "Platform" else null,
                        "${b.offers.size} channel${if (b.offers.size == 1) "" else "s"}", "sign-up ${b.registration}").joinToString(" · "), onClick = { openId = b.id })
                }
            }
        }
    }
    pending?.let { change ->
        val run = { pending = null; act("Done: ${change.confirm}") { change.work() } }
        if (change.destructive) DestructiveConfirmSheet(change.title, change.body, change.confirm, onConfirm = run, onDismiss = { pending = null })
        else ReviewDialog(change.title, change.body, change.confirm, onConfirm = run, onDismiss = { pending = null })
    }
}

@Composable
private fun NewBrandForm(busy: Boolean, onCancel: () -> Unit, onReview: (String, String, String) -> Unit) {
    var id by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var accent by remember { mutableStateOf("#D9A441") }
    Text("Create a brand", style = MaterialTheme.typography.headlineMedium)
    OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    OutlinedTextField(id, { id = it.lowercase().filter { c -> c in 'a'..'z' || c in '0'..'9' } }, label = { Text("Brand id") },
        supportingText = { Text("2 to 40 lowercase letters or digits. It cannot be changed later.") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    OutlinedTextField(accent, { accent = it.trim() }, label = { Text("Accent colour") }, supportingText = { Text("Like #D9A441") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    WideButton("Review…", enabled = !busy && id.isNotBlank() && name.isNotBlank()) { onReview(id, name, accent) }
    TextButton(onClick = onCancel, modifier = Modifier.heightIn(min = MinTap)) { Text("Cancel") }
}

@Composable
private fun BrandDetail(
    brand: PlatformBrand,
    channels: List<PlatformChannel>?,
    busy: Boolean,
    onStatus: (String) -> Unit,
    onUser: (String, String, String) -> Unit,
    onOffer: (Long, String) -> Unit,
    onWithdraw: (com.golddesk.mobile.hub.PlatformOffer) -> Unit,
    onBack: () -> Unit,
) {
    var email by remember(brand.id) { mutableStateOf("") }
    var name by remember(brand.id) { mutableStateOf("") }
    var role by remember(brand.id) { mutableStateOf("owner") }
    var channel by remember(brand.id) { mutableStateOf("") }
    var label by remember(brand.id) { mutableStateOf("") }
    TextButton(onClick = onBack, modifier = Modifier.heightIn(min = MinTap)) { Text("‹ All brands") }
    Text(brand.name, style = MaterialTheme.typography.headlineMedium)
    Hint("${brand.id} · ${if (brand.status == "active") "Active" else "Suspended"} · sign-up ${brand.registration}")
    if (!brand.platform) {
        if (brand.status == "active") ActionButton("Suspend ${brand.name}…", Modifier.fillMaxWidth(), enabled = !busy, danger = true) { onStatus("suspended") }
        else WideButton("Reactivate ${brand.name}…", enabled = !busy) { onStatus("active") }
    }
    SectionTitle("Channels offered")
    if (brand.offers.isEmpty()) Hint("None yet.")
    for (o in brand.offers) {
        AdminRow(o.label.ifBlank { o.name }, "${o.channelId} · members granted it${if (o.live) "" else " · not active"}",
            trailing = { TextButton(onClick = { onWithdraw(o) }, enabled = !busy, modifier = Modifier.heightIn(min = MinTap)) { Text("Withdraw…") } })
    }
    SectionTitle("Offer a channel")
    if (channels != null) {
        val choices = channels.filter { c -> brand.offers.none { it.channelId == c.id } }
        if (choices.isEmpty()) Hint("Every channel is already offered.")
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            for (c in choices) FilterChip(selected = channel == c.id.toString(), onClick = { channel = c.id.toString() }, label = { Text(c.name.ifBlank { c.id.toString() }) }, modifier = Modifier.heightIn(min = MinTap))
        }
    } else {
        OutlinedTextField(channel, { channel = it.filter { c -> c.isDigit() || c == '-' } }, label = { Text("Channel id") }, singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
    }
    Hint("Only members the brand grants it to receive it.")
    OutlinedTextField(label, { label = it }, label = { Text("Name members see (optional)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    WideOutlined("Review offer…", enabled = !busy && channel.toLongOrNull()?.let { it != 0L } == true) { onOffer(channel.toLong(), label) }
    SectionTitle("Add a user")
    Hint("Usually the brand's first user, its owner. They get a one-time password.")
    OutlinedTextField(email, { email = it }, label = { Text("Email") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email), modifier = Modifier.fillMaxWidth())
    OutlinedTextField(name, { name = it }, label = { Text("Name (optional)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    OutlinedTextField(role, { role = it.trim() }, label = { Text("Role") }, supportingText = { Text("owner, admin, staff or customer") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    WideOutlined("Add user", enabled = !busy && email.isNotBlank()) { onUser(email, name, role) }
}

// ---- platform channels -----------------------------------------------------------

@Composable
internal fun PlatformChannelsSection(hub: HubSession, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    val (channels, loadError, reload) = rememberLoad(round) { Platform.channels(hub.client.platformChannels()) }
    var editing by remember { mutableStateOf<PlatformChannel?>(null) }
    var importRows by remember { mutableStateOf<Pair<String, Int>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var reviewEdit by remember { mutableStateOf<PlatformChannel?>(null) }
    var reviewRemove by remember { mutableStateOf<PlatformChannel?>(null) }
    BackHandler(enabled = editing != null) { editing = null }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        error = null
        runCatching {
            val rows = Platform.importRows(readPickedFile(context, uri, 1024 * 1024).toString(Charsets.UTF_8))
            rows to HubJson.parseToJsonElement(rows).let { (it as kotlinx.serialization.json.JsonArray).size }
        }.onSuccess { importRows = it }.onFailure { error = it.message ?: "This file could not be read." }
    }
    fun act(done: String, work: suspend () -> Unit) {
        busy = true; error = null
        scope.launch {
            runCatching { work() }.onSuccess { onInfo(done); editing = null }.onFailure { error = staffError(it) + " Refresh before trying again; it was not sent twice." }
            busy = false; round++; reload()
        }
    }
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Problem(error ?: loadError)
        val c = editing
        if (c == null) {
            Text("Platform channels", style = MaterialTheme.typography.headlineMedium)
            Hint("Every signal channel the platform reads, including new ones first seen on the wire, which start switched off. Each topic of a forum group is a channel of its own.")
            WideButton("Import from a desk settings file", enabled = !busy) { picker.launch(arrayOf("application/json", "text/plain", "application/octet-stream")) }
            if (channels == null && loadError == null) Hint("Loading channels…")
            if (channels?.isEmpty() == true) Hint("No channels yet.")
            val all = channels.orEmpty()
            for (ch in Platform.listed(all)) {
                val where = Platform.topicOf(ch, all).let { if (it.isEmpty()) "${ch.id}" else it }
                AdminRow(ch.name.ifBlank { "Channel ${ch.id}" }, "$where · ${ch.defaultSymbol} · ${if (ch.enabled) "● On" else "○ Off"}", onClick = { editing = ch })
            }
        } else {
            var name by remember(c.id) { mutableStateOf(c.name) }
            var symbol by remember(c.id) { mutableStateOf(c.defaultSymbol) }
            var enabled by remember(c.id) { mutableStateOf(c.enabled) }
            TextButton(onClick = { editing = null }, modifier = Modifier.heightIn(min = MinTap)) { Text("‹ All channels") }
            Text(c.name.ifBlank { "Channel ${c.id}" }, style = MaterialTheme.typography.headlineMedium)
            val where = Platform.topicOf(c, channels.orEmpty())
            Hint("${if (where.isEmpty()) "Channel ${c.id}" else "$where, channel ${c.id}"}. Its reading rules (words, markets, prices) are kept as they are.")
            OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(symbol, { symbol = it.uppercase().trim() }, label = { Text("Default market") }, supportingText = { Text("Used when a message names no market, like XAUUSD") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            ToggleRow("Read this channel", "Off: its messages are ignored on every brand.", enabled) { enabled = it }
            WideButton("Review changes…", enabled = !busy) {
                val next = c.copy(name = name, defaultSymbol = symbol, enabled = enabled)
                error = runCatching { Platform.channelBody(next); null }.getOrElse { it.message }
                if (error == null) reviewEdit = next
            }
            ActionButton("Remove channel…", Modifier.fillMaxWidth(), enabled = !busy, danger = true) { reviewRemove = c }
        }
    }
    reviewRemove?.let { gone ->
        ReviewDialog("Remove ${gone.name.ifBlank { "channel ${gone.id}" }}?", "It disappears from every list and nothing it posts is read or sent again, even if it posts again. Its past signals are kept.",
            "Remove the channel", onConfirm = { reviewRemove = null; act("Channel removed") { hub.client.removePlatformChannel(gone.id) } }, onDismiss = { reviewRemove = null })
    }
    reviewEdit?.let { next ->
        ReviewDialog("Save channel ${next.id}?", "Name: ${next.name}\nDefault market: ${next.defaultSymbol.uppercase()}\n${if (next.enabled) "Read on every brand that is offered it." else "Switched off: its messages are ignored everywhere."}",
            "Save the channel", onConfirm = { reviewEdit = null; act("Channel saved") { hub.client.putPlatformChannel(next.id, Platform.channelBody(next)) } }, onDismiss = { reviewEdit = null })
    }
    importRows?.let { (rows, count) ->
        ReviewDialog("Import $count channel${if (count == 1) "" else "s"}?", "Adds or updates their names, default markets and reading rules. New channels start switched off.",
            "Import the channels", onConfirm = { importRows = null; act("Channels imported") { hub.client.importPlatformChannels(rows) } }, onDismiss = { importRows = null })
    }
}
