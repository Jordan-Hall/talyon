package com.golddesk.mobile.data

import android.content.Context
import android.os.Build
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.DeviceLog
import com.golddesk.mobile.hub.DeviceLogs
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.OtelReporter
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import java.io.File
import java.io.PrintWriter
import java.io.StringWriter
import java.util.UUID

/**
 * Crashes and errors go to the engine and to the brand hub, not just to the phone's log.
 *
 * A crash cannot be sent as it happens — the process is dying — so it is
 * written to a small spool file first and posted on the next launch (both to
 * the local engine once attached and directly to the hub's device logs + OTEL
 * telemetry so crashes that happen before engine startup are still visible).
 * Nothing here blocks the UI.
 */
class Reporter(private val context: Context) {
    private val app = context.applicationContext ?: context
    private val scope = safeBackgroundScope("Reporter")
    private val spool = File(app.filesDir, "reports.ndjson")
    private val hubCrashSpool = File(app.filesDir, "crash-hub.ndjson")
    private var client: CoreClient? = null

    /** Point reports at the engine the app is currently talking to. */
    fun attach(client: CoreClient?) {
        this.client = client
        if (client != null) flush()
    }

    /** Install as the uncaught-exception handler once per process, keeping the platform's. */
    fun installCrashHandler() {
        synchronized(handlerLock) {
            if (crashHandlerInstalled) return
            crashHandlerInstalled = true
            val previous = Thread.getDefaultUncaughtExceptionHandler()
            Thread.setDefaultUncaughtExceptionHandler { thread, error ->
                runCatching {
                    val obj = entry(
                        level = "crash",
                        message = "${error::class.java.simpleName}: ${error.message.orEmpty()}",
                        detail = stackOf(error) + "\nthread=${thread.name}",
                        kind = "app_crash",
                    )
                    spoolLine(obj)
                    spoolHubCrash(obj)
                }
                previous?.uncaughtException(thread, error)
            }
        }
    }

    /**
     * A freeze ("isn't responding") or native crash kills the app without a
     * Kotlin exception, so the crash handler never sees it. Android 11+ keeps
     * historical process exit reasons and traces; each new crash/native crash/ANR
     * is spooled for both the engine and direct hub upload.
     */
    fun spoolFreezes() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        scope.launch {
            runCatching {
                val prefs = app.getSharedPreferences("gd-reporter", Context.MODE_PRIVATE)
                val seen = maxOf(prefs.getLong("exit-seen", 0L), prefs.getLong("anr-seen", 0L))
                val am = app.getSystemService(android.app.ActivityManager::class.java) ?: return@runCatching
                val exits = am.getHistoricalProcessExitReasons(null, 0, 10)
                    .filter {
                        it.timestamp > seen && (
                            it.reason == android.app.ApplicationExitInfo.REASON_ANR ||
                                it.reason == android.app.ApplicationExitInfo.REASON_CRASH ||
                                it.reason == android.app.ApplicationExitInfo.REASON_CRASH_NATIVE ||
                                // Closed by Android, not by a bug: too much background work, or memory.
                                it.reason == android.app.ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE ||
                                it.reason == android.app.ApplicationExitInfo.REASON_LOW_MEMORY
                            )
                    }
                for (exit in exits.sortedBy { it.timestamp }) {
                    val trace = runCatching { exit.traceInputStream?.bufferedReader()?.use { it.readText() } }.getOrNull().orEmpty()
                    val (kind, prefix) = when (exit.reason) {
                        android.app.ApplicationExitInfo.REASON_ANR -> "app_anr" to "App froze (not responding)"
                        android.app.ApplicationExitInfo.REASON_CRASH_NATIVE -> "app_native_crash" to "Native crash"
                        android.app.ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "app_killed" to "Closed by Android (too much background work)"
                        android.app.ApplicationExitInfo.REASON_LOW_MEMORY -> "app_killed" to "Closed by Android (low memory)"
                        else -> "app_crash" to "Process crash"
                    }
                    val obj = buildJsonObject {
                        put("level", "crash")
                        put("kind", kind)
                        put("message", "$prefix: ${exit.description ?: "no detail"}")
                        put("detail", trace.take(20_000))
                        put("client", "android ${Build.MANUFACTURER} ${Build.MODEL} (SDK ${Build.VERSION.SDK_INT})")
                        put("app_version", BuildConfig.APP_VERSION_NAME)
                        put("time_ms", exit.timestamp)
                    }
                    spoolLine(obj)
                    spoolHubCrash(obj)
                }
                exits.maxOfOrNull { it.timestamp }?.let {
                    prefs.edit().putLong("exit-seen", it).putLong("anr-seen", it).apply()
                }
                if (exits.isNotEmpty()) flushToHub()
            }
        }
    }

    /**
     * Upload any spooled crashes/ANRs directly to the brand hub (`POST /v1/me/device-logs`
     * + OTEL trace) when signed in. Runs even before the local engine starts so startup
     * crash loops are always captured on the server.
     */
    fun flushToHub() {
        scope.launch {
            runCatching {
                if (!runCatching { Prefs(app).deviceLogsEnabled }.getOrDefault(true)) return@runCatching
                val hub = HubRuntime.session(app)?.takeIf { it.auth.signedIn } ?: return@runCatching
                val lines = synchronized(hubCrashLock) {
                    hubCrashSpool.takeIf { it.exists() }?.readLines()?.filter { it.isNotBlank() }.orEmpty()
                }
                if (lines.isEmpty()) return@runCatching
                val parsed = lines.takeLast(MAX_SPOOLED).mapNotNull { line ->
                    runCatching { Json.parseToJsonElement(line) as? JsonObject }.getOrNull()
                }
                if (parsed.isEmpty()) {
                    synchronized(hubCrashLock) { runCatching { hubCrashSpool.delete() } }
                    return@runCatching
                }
                val account = runCatching { Prefs(app).activeAccount?.mtLogin }.getOrNull() ?: 0L
                val rows = parsed.map { toHubCrashLog(it, account = account) }
                val sp = app.getSharedPreferences("gd-device-logs", Context.MODE_PRIVATE)
                val deviceId = sp.getString("device_id", null)
                    ?: UUID.randomUUID().toString().also { sp.edit().putString("device_id", it).apply() }
                hub.client.send(
                    "/v1/me/device-logs",
                    "POST",
                    DeviceLogs.body(rows, deviceId, Build.MODEL.orEmpty(), BuildConfig.APP_VERSION_NAME),
                )
                for (row in rows.takeLast(5)) {
                    OtelReporter.emit(
                        app,
                        name = row.kind.replace('_', '.'),
                        startMs = row.atMs,
                        endMs = row.atMs,
                        ok = false,
                        errorMessage = row.message,
                        attributes = mapOf(
                            "crash.kind" to row.kind,
                            "crash.stack" to row.detail["detail"]?.jsonPrimitive?.contentOrNull.orEmpty().take(900),
                        ),
                    )
                }
                synchronized(hubCrashLock) {
                    val remaining = hubCrashSpool.takeIf { it.exists() }?.readLines()?.filter { it.isNotBlank() }.orEmpty()
                    if (remaining.size <= lines.size) {
                        runCatching { hubCrashSpool.delete() }
                    } else {
                        runCatching { hubCrashSpool.writeText(remaining.drop(lines.size).joinToString("\n") + "\n") }
                    }
                }
            }
        }
    }

    fun error(message: String, error: Throwable? = null) {
        send(entry("error", message, error?.let { stackOf(it) }.orEmpty()))
    }

    fun warn(message: String, detail: String = "") {
        send(entry("warn", message, detail))
    }

    private fun send(e: JsonObject) {
        val c = client ?: run { spoolLine(e); return }
        scope.launch {
            runCatching { c.log(e) }.onFailure { spoolLine(e) }
        }
    }

    /** Post anything written while the engine was unreachable, then clear it. */
    fun flush() {
        val c = client ?: return
        scope.launch {
            val lines = runCatching { spool.takeIf { it.exists() }?.readLines() }.getOrNull().orEmpty()
            if (lines.isEmpty()) return@launch
            runCatching { spool.delete() }
            for (line in lines.takeLast(MAX_SPOOLED)) {
                val obj = runCatching { Json.parseToJsonElement(line) as? JsonObject }.getOrNull() ?: continue
                runCatching { c.log(obj) }.onFailure { spoolLine(obj); return@launch }
            }
        }
    }

    private fun entry(level: String, message: String, detail: String, kind: String = ""): JsonObject = buildJsonObject {
        put("level", level)
        if (kind.isNotBlank()) put("kind", kind)
        put("message", message)
        put("detail", detail)
        put("client", "android ${Build.MANUFACTURER} ${Build.MODEL} (SDK ${Build.VERSION.SDK_INT})")
        put("app_version", BuildConfig.APP_VERSION_NAME)
        put("time_ms", System.currentTimeMillis())
    }

    @Synchronized
    private fun spoolLine(e: JsonObject) {
        runCatching {
            if (spool.length() > SPOOL_MAX_BYTES) spool.delete()
            spool.appendText(e.toString() + "\n")
        }
    }

    private fun spoolHubCrash(e: JsonObject) {
        synchronized(hubCrashLock) {
            runCatching {
                if (hubCrashSpool.length() > SPOOL_MAX_BYTES) hubCrashSpool.delete()
                hubCrashSpool.appendText(e.toString() + "\n")
            }
        }
    }

    private fun stackOf(t: Throwable): String {
        val w = StringWriter()
        t.printStackTrace(PrintWriter(w))
        return w.toString().take(20_000)
    }

    companion object {
        const val MAX_SPOOLED = 50
        const val SPOOL_MAX_BYTES = 256L * 1024
        private val handlerLock = Any()
        private val hubCrashLock = Any()
        @Volatile private var crashHandlerInstalled = false

        /**
         * Convert a spooled crash/ANR JSON entry into a bounded [DeviceLog] row for
         * `POST /v1/me/device-logs` so stack traces fit within the hub's 8 KB detail cap.
         */
        fun toHubCrashLog(
            entry: JsonObject,
            account: Long = 0L,
            id: String = UUID.randomUUID().toString(),
            nowMs: Long = System.currentTimeMillis(),
        ): DeviceLog {
            val kind = entry["kind"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: "app_crash"
            val message = entry["message"]?.jsonPrimitive?.contentOrNull.orEmpty().ifBlank { "App crash" }
            val rawDetail = entry["detail"]?.jsonPrimitive?.contentOrNull.orEmpty()
            val client = entry["client"]?.jsonPrimitive?.contentOrNull.orEmpty()
            val appVersion = entry["app_version"]?.jsonPrimitive?.contentOrNull.orEmpty()
            val atMs = entry["time_ms"]?.jsonPrimitive?.longOrNull?.takeIf { it > 0L } ?: nowMs
            val detail = DeviceLogs.bounded(
                buildJsonObject {
                    if (client.isNotBlank()) put("client", client.take(200))
                    if (appVersion.isNotBlank()) put("app_version", appVersion.take(64))
                    if (rawDetail.isNotBlank()) put("detail", rawDetail.take(6_500))
                },
            )
            return DeviceLog(
                id = id,
                atMs = atMs,
                level = "error",
                kind = kind,
                message = DeviceLogs.clip(message),
                detail = detail,
                account = account,
            )
        }

        /**
         * True for a transient loopback socket failure against the phone's own
         * embedded engine (`127.0.0.1` / `localhost`) while it is restarting or
         * rotating ports. These recover automatically and should not spam a red
         * `ERROR` or toast raw loopback ports to the user.
         */
        fun isTransientLoopbackFailure(throwable: Throwable?): Boolean {
            var cur = throwable
            var depth = 0
            while (cur != null && depth < 8) {
                val msg = cur.message.orEmpty()
                val isLoopback = msg.contains("127.0.0.1") || msg.contains("localhost", ignoreCase = true)
                val isSocket = cur is java.net.ConnectException ||
                    cur is java.net.SocketException ||
                    cur is java.io.EOFException
                if (isSocket && isLoopback) return true
                cur = cur.cause
                depth++
            }
            return false
        }
    }
}
