package com.golddesk.mobile.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.hub.DeviceLog
import com.golddesk.mobile.hub.DeviceLogs
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.net.HttpURLConnection
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.text.SimpleDateFormat
import java.util.Locale
import java.util.TimeZone
import java.util.UUID

/** One reachability test: a line to show, and whether it worked. */
internal data class Probe(val line: String, val ok: Boolean)

/**
 * "Why will my MT5 account not connect?" in one tap: what this phone, its
 * network, the brand's hub and the broker's own address each say, as plain
 * text that is safe to send. It never contains a password, a token or a
 * session: only account numbers, server names, addresses, error messages and
 * timings. Shared by Settings → About and the Connect MT5 form.
 */
internal object ConnectionDiagnostics {
    private const val PROBE_TIMEOUT_MS = 4_000
    private const val DETAIL_MAX = 7_000

    /** `host:port,host:port` as the broker lists them, at most eight. */
    fun endpoints(address: String): List<Pair<String, Int>> =
        address.split(',').map { it.trim() }.filter { it.isNotEmpty() }.mapNotNull { part ->
            val port = part.substringAfterLast(':', "").toIntOrNull() ?: return@mapNotNull null
            val host = part.substringBeforeLast(':').trim().trim('[', ']')
            if (host.isBlank() || port !in 1..65535) null else host to port
        }.take(8)

    /**
     * What the numbers mean, in words, most useful first. Pure, so it is tested.
     * [hubOk] and [controlOk] are null when they could not be tried.
     */
    fun verdict(
        signedIn: Boolean,
        networkUp: Boolean,
        hubOk: Boolean?,
        brokerProbes: List<Probe>,
        controlOk: Boolean?,
        brokerError: String?,
    ): List<String> = buildList {
        if (!networkUp) add("This phone has no working internet connection. Connect to Wi-Fi or mobile data and run the check again.")
        else if (hubOk == false) add("This phone cannot reach the ${BuildConfig.BRAND_NAME} server. Check the connection, a VPN or ad blocker, and try again.")
        if (!signedIn) add("You are not signed in to ${BuildConfig.BRAND_NAME}. Sign in again under Account, then connect the MT5 account.")
        if (brokerProbes.isNotEmpty()) {
            val open = brokerProbes.count { it.ok }
            when {
                open == 0 && controlOk == true ->
                    add("The broker's ports did not open although normal internet works: this network (Wi-Fi, mobile carrier or a VPN) is blocking the broker. Try mobile data instead of Wi-Fi, or the other way round, or switch any VPN off.")
                open == 0 -> add("The broker did not answer on any port.")
                open < brokerProbes.size -> add("The broker answers on some ports and not others ($open of ${brokerProbes.size} open). That can still connect.")
                else -> add("The broker is reachable from here, so the problem is the login itself: check the account number, the server name and that this is the trading (master) password, not the investor password.")
            }
        }
        if (!brokerError.isNullOrBlank()) add("The MT5 link last reported: $brokerError")
        if (isEmpty()) add("Nothing obviously wrong from this phone. Send this report so it can be checked on the server.")
    }

    private fun time(): String = SimpleDateFormat("yyyy-MM-dd HH:mm:ss 'UTC'", Locale.US).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(java.util.Date())

    /** The kind of network and whether Android thinks the internet works on it. */
    private fun network(context: Context): Pair<String, Boolean> = runCatching {
        val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val net = cm.activeNetwork ?: return@runCatching "no active network" to false
        val caps = cm.getNetworkCapabilities(net) ?: return@runCatching "unknown" to true
        val kinds = listOf(
            NetworkCapabilities.TRANSPORT_WIFI to "Wi-Fi",
            NetworkCapabilities.TRANSPORT_CELLULAR to "mobile data",
            NetworkCapabilities.TRANSPORT_VPN to "VPN",
            NetworkCapabilities.TRANSPORT_ETHERNET to "ethernet",
        ).filter { caps.hasTransport(it.first) }.map { it.second }
        val verified = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
        val metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        "${kinds.joinToString(" + ").ifEmpty { "other" }}, internet ${if (verified) "verified" else "NOT verified"}${if (metered) ", metered" else ""}" to verified
    }.getOrDefault("unknown" to true)

    private fun why(e: Throwable) = "${e.javaClass.simpleName}${e.message?.takeIf { it.isNotBlank() }?.let { ": ${it.take(90)}" }.orEmpty()}"

    /** DNS, then a TCP connect to the first IPv4 and the first IPv6 address of [host]. */
    private suspend fun tcp(host: String, port: Int): List<Probe> = withContext(Dispatchers.IO) {
        val addresses = runCatching { InetAddress.getAllByName(host).toList() }
            .getOrElse { return@withContext listOf(Probe("$host:$port  DNS FAILED (${why(it)})", false)) }
        val chosen = listOfNotNull(addresses.firstOrNull { it is Inet4Address }, addresses.firstOrNull { it is Inet6Address })
        chosen.map { address ->
            val started = System.nanoTime()
            val result = runCatching { Socket().use { it.connect(InetSocketAddress(address, port), PROBE_TIMEOUT_MS) } }
            val ms = (System.nanoTime() - started) / 1_000_000
            val family = if (address is Inet4Address) "IPv4" else "IPv6"
            result.fold(
                { Probe("$host:$port  $family ${address.hostAddress}  open, $ms ms", true) },
                { Probe("$host:$port  $family ${address.hostAddress}  FAILED after $ms ms (${why(it)})", false) },
            )
        }
    }

    private suspend fun health(hubUrl: String): Pair<String, Boolean> = withContext(Dispatchers.IO) {
        if (hubUrl.isBlank()) return@withContext "no server address in this build" to false
        val started = System.nanoTime()
        runCatching {
            val c = (URI("${hubUrl.trimEnd('/')}/health").toURL().openConnection() as HttpURLConnection).apply {
                connectTimeout = PROBE_TIMEOUT_MS; readTimeout = PROBE_TIMEOUT_MS
            }
            val code = c.responseCode
            c.disconnect()
            "HTTP $code in ${(System.nanoTime() - started) / 1_000_000} ms" to (code in 200..299)
        }.getOrElse { "FAILED (${why(it)})" to false }
    }

    /**
     * Runs every test and returns the report. [typedLogin] and [typedServer]
     * are what is in the Connect form, if it is open: the account may not be
     * saved yet when the connection fails.
     */
    suspend fun run(
        context: Context,
        prefs: Prefs,
        session: CoreSession?,
        typedLogin: String = "",
        typedServer: String = "",
    ): String = coroutineScope {
        val app = context.applicationContext
        val saved = runCatching { prefs.activeAccount }.getOrNull()
        val hubUrl = HubRuntime.hubUrl(app)
        val hub = HubRuntime.session(app)
        val signedIn = hub?.auth?.signedIn == true
        val (net, networkUp) = network(app)
        val hubHost = runCatching { URI(hubUrl).host }.getOrNull()

        val login = typedLogin.toLongOrNull()?.takeIf { it > 0 } ?: saved?.mtLogin?.takeIf { it > 0 }
        val server = typedServer.ifBlank { saved?.mtServer.orEmpty() }

        // The connection details the hub gives for this account: the same call a failed connect makes.
        var profileLine = "not tried (no account yet, or not signed in)"
        var address = saved?.nativeAddress.orEmpty()
        if (hub != null && signedIn && login != null && server.isNotBlank()) {
            profileLine = runCatching {
                val registered = hub.client.accounts().firstOrNull { it.login == login && it.server.equals(server, ignoreCase = true) }
                if (registered == null) "this account is not registered with ${BuildConfig.BRAND_NAME} yet"
                else {
                    val bundle = hub.client.nativeProfile(registered.id)
                    val fromHub = runCatching { Json.parseToJsonElement(bundle).jsonObject["address"]?.jsonPrimitive?.contentOrNull }.getOrNull().orEmpty()
                    if (fromHub.isNotBlank()) address = fromHub
                    "received, ${endpoints(fromHub).size} broker address(es)"
                }
            }.getOrElse { "FAILED (${why(it)})" }
        }

        val brokerAsync = endpoints(address).map { (h, p) -> async { tcp(h, p) } }
        val controlAsync = async { if (hubHost != null) tcp(hubHost, 443) else emptyList() }
        val healthAsync = async { health(hubUrl) }
        val broker = brokerAsync.flatMap { it.await() }
        val control = controlAsync.await()
        val (healthLine, hubOk) = healthAsync.await()

        val engine = EngineService.phoneEngine.value
        val status = session?.state?.engine
        val brokerError = status?.brokerError?.takeIf { it.isNotBlank() } ?: engine.error?.takeIf { it.isNotBlank() }

        buildString {
            appendLine("Connection check · ${BuildConfig.BRAND_NAME} ${BuildConfig.APP_VERSION_NAME} (${BuildConfig.BUILD_STAMP})")
            appendLine("Time: ${time()}")
            appendLine("Phone: ${Build.MANUFACTURER} ${Build.MODEL} · Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
            appendLine("Network: $net")
            appendLine("${BuildConfig.BRAND_NAME} server: ${hubHost ?: "—"} · $healthLine")
            appendLine("${BuildConfig.BRAND_NAME} sign-in: ${if (signedIn) "signed in" else "NOT signed in"}")
            appendLine("MT5 account: ${login ?: "none"} on ${server.ifBlank { "no server" }}${saved?.let { " · mode ${it.mode}" }.orEmpty()}")
            appendLine("Connection details from ${BuildConfig.BRAND_NAME}: $profileLine")
            appendLine("Engine on this phone: ${if (engine.running) "running" else "not running"}${engine.error?.takeIf { it.isNotBlank() }?.let { " · error: $it" }.orEmpty()}")
            if (status != null) appendLine("Broker link: ${status.transport} · ${if (status.transportUp) "up" else "DOWN"}${status.brokerError?.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()}")
            appendLine("Broker reachability (${PROBE_TIMEOUT_MS / 1000} s limit):")
            if (broker.isEmpty()) appendLine("  no broker address saved on this phone yet")
            broker.forEach { appendLine("  ${it.line}") }
            if (control.isNotEmpty()) {
                appendLine("Control, normal internet to ${BuildConfig.BRAND_NAME}:")
                control.forEach { appendLine("  ${it.line}") }
            }
            appendLine("What this means:")
            verdict(signedIn, networkUp, hubOk, broker, control.takeIf { it.isNotEmpty() }?.any { it.ok }, brokerError).forEach { appendLine("  • $it") }
        }.trim()
    }

    /**
     * Sends the report to the brand's hub as a support log row, when signed in
     * and phone logs are on. False means it stayed on the phone: share it by hand.
     */
    suspend fun send(context: Context, prefs: Prefs, report: String): Boolean {
        val app = context.applicationContext
        if (!prefs.deviceLogsEnabled) return false
        val hub = HubRuntime.session(app)?.takeIf { it.auth.signedIn } ?: return false
        val sp = app.getSharedPreferences("gd-device-logs", Context.MODE_PRIVATE)
        val deviceId = sp.getString("device_id", null) ?: UUID.randomUUID().toString().also { sp.edit().putString("device_id", it).apply() }
        val row = DeviceLog(
            id = UUID.randomUUID().toString(),
            atMs = System.currentTimeMillis(),
            level = "warning",
            kind = "diagnostic",
            message = DeviceLogs.clip(report),
            detail = buildJsonObject { put("report", JsonPrimitive(report.take(DETAIL_MAX))) },
            account = runCatching { prefs.activeAccount?.mtLogin }.getOrNull() ?: 0L,
        )
        return runCatching {
            hub.client.send("/v1/me/device-logs", "POST", DeviceLogs.body(listOf(row), deviceId, Build.MODEL.orEmpty(), BuildConfig.APP_VERSION_NAME))
        }.isSuccess
    }
}

/** The "Run connection check" button, with the report, Share and Copy. */
@Composable
internal fun ConnectionCheckCard(
    prefs: Prefs,
    session: CoreSession?,
    typedLogin: String = "",
    typedServer: String = "",
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var running by remember { mutableStateOf(false) }
    var report by remember { mutableStateOf<String?>(null) }
    var note by remember { mutableStateOf("") }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(
            enabled = !running,
            onClick = {
                running = true; note = ""
                scope.launch {
                    val text = ConnectionDiagnostics.run(context, prefs, session, typedLogin, typedServer)
                    report = text
                    note = if (ConnectionDiagnostics.send(context, prefs, text)) "Sent to ${BuildConfig.BRAND_NAME} support." else "Not sent automatically: tap Share to send it."
                    running = false
                }
            },
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) { Text(if (running) "Checking…" else "Run connection check") }
        report?.let { text ->
            SelectionContainer {
                Text(text, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
            }
            if (note.isNotBlank()) Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(
                    onClick = {
                        val send = Intent(Intent.ACTION_SEND).apply {
                            type = "text/plain"
                            putExtra(Intent.EXTRA_SUBJECT, "${BuildConfig.BRAND_NAME} connection check")
                            putExtra(Intent.EXTRA_TEXT, text)
                        }
                        runCatching { context.startActivity(Intent.createChooser(send, "Send connection check").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                    },
                    modifier = Modifier.weight(1f).heightIn(min = MinTap),
                ) { Text("Share") }
                OutlinedButton(
                    onClick = {
                        (context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager)
                            ?.setPrimaryClip(ClipData.newPlainText("Connection check", text))
                        note = "Copied."
                    },
                    modifier = Modifier.weight(1f).heightIn(min = MinTap),
                ) { Text("Copy") }
            }
        }
    }
}
