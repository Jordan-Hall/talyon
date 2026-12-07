package com.golddesk.mobile.data

import android.content.Context
import android.os.Build
import com.golddesk.mobile.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.io.File
import java.io.PrintWriter
import java.io.StringWriter

/**
 * Crashes and errors go to the engine, not just to the phone's log.
 *
 * A crash cannot be sent as it happens — the process is dying — so it is
 * written to a small spool file first and posted on the next launch. Everything
 * else (a failed order, an unreachable engine) is posted as it happens, and
 * spooled if that post fails too. Nothing here blocks the UI, and a report that
 * cannot be delivered is dropped rather than retried forever.
 */
class Reporter(private val context: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val spool = File(context.filesDir, "reports.ndjson")
    private var client: CoreClient? = null

    /** Point reports at the engine the app is currently talking to. */
    fun attach(client: CoreClient?) {
        this.client = client
        if (client != null) flush()
    }

    /** Install as the uncaught-exception handler, keeping the platform's. */
    fun installCrashHandler() {
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            runCatching { spoolLine(entry("crash", "${error::class.java.simpleName}: ${error.message}", stackOf(error) + "\nthread=${thread.name}")) }
            previous?.uncaughtException(thread, error)
        }
    }

    /**
     * A freeze ("isn't responding") kills the app without an exception, so the
     * crash handler never sees it. Android keeps the frozen threads' stacks;
     * each one not reported yet is spooled with the rest.
     */
    fun spoolFreezes() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        scope.launch {
            runCatching {
                val prefs = context.getSharedPreferences("gd-reporter", Context.MODE_PRIVATE)
                val seen = prefs.getLong("anr-seen", 0L)
                val am = context.getSystemService(android.app.ActivityManager::class.java)
                val freezes = am.getHistoricalProcessExitReasons(null, 0, 10)
                    .filter { it.reason == android.app.ApplicationExitInfo.REASON_ANR && it.timestamp > seen }
                for (f in freezes.sortedBy { it.timestamp }) {
                    val trace = runCatching { f.traceInputStream?.bufferedReader()?.use { it.readText() } }.getOrNull().orEmpty()
                    spoolLine(buildJsonObject {
                        put("level", "crash")
                        put("message", "App froze (not responding): ${f.description ?: "no detail"}")
                        put("detail", trace.take(20_000))
                        put("client", "android ${Build.MANUFACTURER} ${Build.MODEL} (SDK ${Build.VERSION.SDK_INT})")
                        put("app_version", BuildConfig.APP_VERSION_NAME)
                        put("time_ms", f.timestamp)
                    })
                }
                freezes.maxOfOrNull { it.timestamp }?.let { prefs.edit().putLong("anr-seen", it).apply() }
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
                val obj = runCatching { kotlinx.serialization.json.Json.parseToJsonElement(line) as? JsonObject }.getOrNull() ?: continue
                runCatching { c.log(obj) }.onFailure { spoolLine(obj); return@launch }
            }
        }
    }

    private fun entry(level: String, message: String, detail: String): JsonObject = buildJsonObject {
        put("level", level)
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

    private fun stackOf(t: Throwable): String {
        val w = StringWriter()
        t.printStackTrace(PrintWriter(w))
        return w.toString().take(20_000)
    }

    companion object {
        const val MAX_SPOOLED = 50
        const val SPOOL_MAX_BYTES = 256L * 1024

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
