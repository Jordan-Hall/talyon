package com.golddesk.mobile.hub

import android.content.Context
import android.os.Build
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.Prefs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.security.SecureRandom
import java.util.UUID

data class OtelSpan(
    val name: String,
    val startMs: Long,
    val endMs: Long,
    val ok: Boolean,
    val errorMessage: String = "",
    val traceId: String = OtelReporter.newTraceId(),
    val spanId: String = OtelReporter.newSpanId(),
    val parentSpanId: String? = null,
    val kind: Int = 3, // OTLP SPAN_KIND_CLIENT
    val attributes: Map<String, String> = emptyMap(),
)

/**
 * Lightweight W3C OpenTelemetry OTLP/HTTP JSON span reporter.
 *
 * Posts traces to `POST /v1/me/telemetry/traces` on the brand hub whenever signed in,
 * including BEFORE the local MT5 engine connects (or when startup fails). Strictly
 * scrubs any secret/password/token keys before serialization.
 */
object OtelReporter {
    private val rng = SecureRandom()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private const val MAX_ATTR_LEN = 1024
    private const val MAX_MSG_LEN = 1500

    private val SECRET_KEYS = listOf(
        "password", "passwd", "passphrase", "token", "secret",
        "authorization", "cookie", "api_key", "apikey", "private_key", "credential",
    )

    fun newTraceId(): String = randomHex(16)
    fun newSpanId(): String = randomHex(8)

    private fun randomHex(bytes: Int): String {
        val buf = ByteArray(bytes)
        rng.nextBytes(buf)
        if (buf.all { it == 0.toByte() }) buf[bytes - 1] = 1
        return buf.joinToString("") { "%02x".format(it) }
    }

    fun isSecretKey(key: String): Boolean {
        val lower = key.lowercase()
        return SECRET_KEYS.any { lower.contains(it) }
    }

    fun scrub(attributes: Map<String, String>): Map<String, String> =
        attributes.entries.associate { (k, v) ->
            val key = k.trim().take(128)
            val value = if (isSecretKey(key)) "(removed)" else v.trim().take(MAX_ATTR_LEN)
            key to value
        }.filterKeys { it.isNotEmpty() }

    fun buildOtlpJson(
        serviceName: String,
        appVersion: String,
        tenantId: String,
        deviceId: String,
        deviceModel: String,
        osVersion: String,
        spans: List<OtelSpan>,
    ): JsonObject = buildJsonObject {
        put("resourceSpans", buildJsonArray {
            add(buildJsonObject {
                put("resource", buildJsonObject {
                    put("attributes", buildJsonArray {
                        add(kv("service.name", serviceName))
                        add(kv("service.version", appVersion))
                        add(kv("app.version", appVersion))
                        add(kv("brand.tenant", tenantId))
                        add(kv("device.id", deviceId))
                        add(kv("device.model", deviceModel))
                        add(kv("os.type", "android"))
                        add(kv("os.version", osVersion))
                    })
                })
                put("scopeSpans", buildJsonArray {
                    add(buildJsonObject {
                        put("scope", buildJsonObject {
                            put("name", "golddesk-android-otel")
                            put("version", appVersion)
                        })
                        put("spans", buildJsonArray {
                            spans.forEach { span ->
                                val cleanAttrs = scrub(span.attributes)
                                val startNs = (span.startMs.coerceAtLeast(0L) * 1_000_000L).toString()
                                val endNs = (span.endMs.coerceAtLeast(span.startMs) * 1_000_000L).toString()
                                add(buildJsonObject {
                                    put("traceId", span.traceId)
                                    put("spanId", span.spanId)
                                    span.parentSpanId?.takeIf { it.isNotBlank() }?.let { put("parentSpanId", it) }
                                    put("name", span.name.trim().take(160))
                                    put("kind", span.kind)
                                    put("startTimeUnixNano", startNs)
                                    put("endTimeUnixNano", endNs)
                                    put("attributes", buildJsonArray {
                                        cleanAttrs.forEach { (k, v) -> add(kv(k, v)) }
                                    })
                                    put("status", buildJsonObject {
                                        put("code", if (span.ok) 1 else 2)
                                        put("message", if (span.ok) "" else span.errorMessage.trim().take(MAX_MSG_LEN))
                                    })
                                })
                            }
                        })
                    })
                })
            })
        })
    }

    private fun kv(key: String, value: String): JsonObject = buildJsonObject {
        put("key", key)
        put("value", buildJsonObject {
            put("stringValue", if (isSecretKey(key)) "(removed)" else value.take(MAX_ATTR_LEN))
        })
    }

    private fun deviceId(context: Context): String {
        val sp = context.applicationContext.getSharedPreferences("gd-device-logs", Context.MODE_PRIVATE)
        return sp.getString("device_id", null)
            ?: UUID.randomUUID().toString().also { sp.edit().putString("device_id", it).apply() }
    }

    /** Non-blocking fire-and-forget span emission to the brand hub's OTLP relay. */
    fun emit(
        context: Context,
        name: String,
        startMs: Long,
        endMs: Long = System.currentTimeMillis(),
        ok: Boolean = true,
        errorMessage: String? = null,
        traceId: String = newTraceId(),
        parentSpanId: String? = null,
        attributes: Map<String, String> = emptyMap(),
    ) {
        val app = context.applicationContext
        if (!runCatching { Prefs(app).deviceLogsEnabled }.getOrDefault(true)) return
        val hub = HubRuntime.session(app)?.takeIf { it.auth.signedIn } ?: return
        val span = OtelSpan(
            name = name,
            startMs = startMs,
            endMs = endMs.coerceAtLeast(startMs),
            ok = ok,
            errorMessage = errorMessage.orEmpty(),
            traceId = traceId,
            parentSpanId = parentSpanId,
            attributes = attributes,
        )
        val payload = buildOtlpJson(
            serviceName = "golddesk-android",
            appVersion = BuildConfig.APP_VERSION_NAME,
            tenantId = BuildConfig.HUB_TENANT,
            deviceId = runCatching { deviceId(app) }.getOrDefault("unknown"),
            deviceModel = Build.MODEL.orEmpty(),
            osVersion = Build.VERSION.RELEASE.orEmpty(),
            spans = listOf(span),
        )
        scope.launch {
            runCatching {
                hub.client.send("/v1/me/telemetry/traces", "POST", payload)
            }
        }
    }
}
