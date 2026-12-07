package com.golddesk.mobile.data

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.util.concurrent.TimeUnit

/**
 * Client for the local MT5 bridge (the laptop that runs the terminal via the
 * official MetaTrader5 API). Gives the app the full order set, real-time quotes
 * over Server-Sent Events, and price alerts that fire webhooks.
 *
 * Separate from [DeskApi] (which talks to the gold-desk control plane) so the
 * two contracts stay independent. Orders are dry-run on the bridge unless the
 * bridge is explicitly armed, so `placeOrder` is safe to call for validation.
 */
class BridgeApi(private val baseUrl: String, private val token: String = "") {

    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true }
    private val jsonType = "application/json; charset=utf-8".toMediaType()

    // The price stream is long-lived and must not time out; every other call
    // must, or a terminal that hangs — logging in to an unreachable server, say
    // — leaves the app waiting on a spinner with no way back.
    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.SECONDS) // 0 = no timeout, needed for the SSE stream
        .build()

    private val callClient = client.newBuilder()
        .readTimeout(30, TimeUnit.SECONDS)
        .build()
    private val writeClient = callClient.newBuilder().retryOnConnectionFailure(false).build()

    private fun url(path: String) = baseUrl.trimEnd('/') + path

    private fun req(path: String): Request.Builder {
        val b = Request.Builder().url(url(path))
        if (token.isNotBlank()) b.header("Authorization", "Bearer $token")
        return b
    }

    private suspend fun getString(path: String): String = withIo {
        callClient.newCall(req(path).get().build()).execute().use { r ->
            val body = r.body?.string().orEmpty()
            if (!r.isSuccessful) throw DeskError(r.code, detailOf(body))
            body
        }
    }

    private suspend fun postString(path: String, payload: String): String = withIo {
        writeClient.newCall(
            req(path).post(payload.toRequestBody(jsonType)).build()
        ).execute().use { r ->
            val body = r.body?.string().orEmpty()
            if (!r.isSuccessful) throw DeskError(r.code, detailOf(body))
            body
        }
    }

    private suspend inline fun <T> withIo(crossinline block: () -> T): T =
        kotlinx.coroutines.withContext(Dispatchers.IO) { block() }

    private fun detailOf(body: String): String = runCatching {
        (json.parseToJsonElement(body) as? kotlinx.serialization.json.JsonObject)
            ?.get("detail")?.toString()?.trim('"').orEmpty()
    }.getOrDefault("").ifBlank { body }

    suspend fun quote(symbol: String): Quote =
        json.decodeFromString(Quote.serializer(), getString("/quote/$symbol"))

    /** Re-point the shared terminal at another account (MT5's File -> Login). */
    suspend fun login(login: Long, server: String, password: String): String =
        postString("/login", buildJsonObject {
            put("login", login)
            put("server", server)
            put("password", password)
        }.toString())

    /** Validate (and, if the bridge is armed + confirm=true, place) an order. */
    suspend fun placeOrder(cmd: OrderCmd): String {
        require(!cmd.confirm || (cmd.expectedLogin != null && !cmd.expectedServer.isNullOrBlank() && !cmd.commandId.isNullOrBlank())) {
            "Confirmed orders require the reviewed account and a stable command ID"
        }
        return postString("/order", json.encodeToString(OrderCmd.serializer(), cmd))
    }

    suspend fun validateOrder(cmd: OrderCmd): String =
        postString("/order/validate", json.encodeToString(OrderCmd.serializer(), cmd))

    suspend fun createAlert(req: AlertDraft): AlertInfo =
        json.decodeFromString(AlertInfo.serializer(), postString("/alerts", json.encodeToString(AlertDraft.serializer(), req)))

    suspend fun listAlerts(): List<AlertInfo> =
        json.decodeFromString(kotlinx.serialization.builtins.ListSerializer(AlertInfo.serializer()), getString("/alerts"))

    suspend fun deleteAlert(id: String): String = withIo {
        callClient.newCall(req("/alerts/$id").delete().build()).execute().use { r ->
            val body = r.body?.string().orEmpty()
            if (!r.isSuccessful) throw DeskError(r.code, detailOf(body))
            body
        }
    }

    /**
     * Live price + alert stream as a cold Flow of [StreamEvent]. Collect it from
     * a coroutine; cancelling the collector closes the HTTP stream. Emits quotes
     * (type="quote") and alert triggers (type="alert").
     */
    fun stream(): Flow<StreamEvent> = flow {
        val resp = client.newCall(req("/stream").get().build()).execute()
        resp.body?.source()?.use { source ->
            while (!source.exhausted()) {
                val line = source.readUtf8Line() ?: break
                if (line.startsWith("data:")) {
                    val payload = line.removePrefix("data:").trim()
                    if (payload.isNotEmpty() && payload != "{}") {
                        runCatching { json.decodeFromString(StreamEvent.serializer(), payload) }
                            .getOrNull()?.let { emit(it) }
                    }
                }
            }
        }
    }.flowOn(Dispatchers.IO)
}

@Serializable
data class Quote(
    val symbol: String,
    val bid: Double,
    val ask: Double,
    val time: Long = 0,
    val digits: Int = 0,
)

@Serializable
data class OrderCmd(
    val action: String,                 // buy|sell|buy_limit|sell_limit|buy_stop|sell_stop|
                                        // modify_sltp|modify_pending|close|partial_close|cancel
    val symbol: String? = null,
    val volume: Double? = null,
    val price: Double? = null,
    val sl: Double? = null,
    val tp: Double? = null,
    val position: Long? = null,
    val order: Long? = null,
    val comment: String = "mobile",
    @SerialName("command_id") val commandId: String? = null,
    val confirm: Boolean = false,
    @SerialName("expected_login") val expectedLogin: Long? = null,
    @SerialName("expected_server") val expectedServer: String? = null,
    @SerialName("deadline_ms") val deadlineMs: Long? = null,
)

@Serializable
data class StreamEvent(
    val type: String,                   // quote|alert
    val symbol: String? = null,
    val bid: Double? = null,
    val ask: Double? = null,
    val condition: String? = null,
    val price: Double? = null,
    val level: Double? = null,
)
