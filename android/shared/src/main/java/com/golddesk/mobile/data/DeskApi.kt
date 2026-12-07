package com.golddesk.mobile.data

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException
import java.util.UUID
import java.util.concurrent.TimeUnit

/** A failed call, carrying the server's own reason so it can be shown verbatim. */
class DeskError(val code: Int, val detail: String) : IOException(detail)

/**
 * Client for the desk's mobile control plane.
 *
 * Two rules are enforced here rather than left to call sites. Every mutating
 * request carries an Idempotency-Key, because the desk deduplicates on it and a
 * retry after a dropped response must not open a second position. And trades go
 * through preview first, so the price and size are ones the server has already
 * risk-checked and signed.
 */
class DeskApi(private val baseUrl: String, private val token: String) {

    private val json = Json { ignoreUnknownKeys = true; isLenient = true }

    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .build()

    private val jsonType = "application/json; charset=utf-8".toMediaType()

    private fun url(path: String) = baseUrl.trimEnd('/') + path

    private fun builder(path: String) = Request.Builder()
        .url(url(path))
        .header("Authorization", "Bearer $token")
        .header("Accept", "application/json")

    private suspend fun call(request: Request): String = withContext(Dispatchers.IO) {
        client.newCall(request).execute().use { response ->
            val body = response.body?.string().orEmpty()
            if (!response.isSuccessful) {
                throw DeskError(response.code, detailOf(body).ifBlank { "HTTP ${response.code}" })
            }
            body
        }
    }

    /** FastAPI reports failures as {"detail": ...}; surface that, not a status code. */
    private fun detailOf(body: String): String = runCatching {
        val element = json.parseToJsonElement(body)
        val detail = element.let { it as? kotlinx.serialization.json.JsonObject }?.get("detail")
        detail?.toString()?.trim('"').orEmpty()
    }.getOrDefault("")

    private fun body(value: String): RequestBody = value.toRequestBody(jsonType)

    private fun emptyBody(): RequestBody = ByteArray(0).toRequestBody(null, 0, 0)

    private fun mutating(path: String, payload: String? = null): Request =
        builder(path)
            .header("Idempotency-Key", UUID.randomUUID().toString())
            .post(payload?.let { body(it) } ?: emptyBody())
            .build()

    suspend fun status(): Status =
        json.decodeFromString(Status.serializer(), call(builder("/api/v1/status").get().build()))

    /** Prices and risk-checks a trade without placing it. */
    suspend fun preview(request: TradeRequest): TradePreview {
        val payload = json.encodeToString(TradeRequest.serializer(), request)
        val response = call(builder("/api/v1/trade/preview").post(body(payload)).build())
        return json.decodeFromString(TradePreview.serializer(), response)
    }

    /** Places a previously previewed trade. Requires the token from [preview]. */
    suspend fun trade(request: TradeRequest): String {
        val payload = json.encodeToString(TradeRequest.serializer(), request)
        return call(mutating("/api/v1/trade", payload))
    }

    suspend fun close(symbol: String, ticket: Long) =
        call(mutating("/api/v1/$symbol/positions/$ticket/close"))

    suspend fun breakeven(symbol: String, ticket: Long) =
        call(mutating("/api/v1/$symbol/positions/$ticket/breakeven"))

    suspend fun partial(symbol: String, ticket: Long, fraction: Double) = call(
        mutating(
            "/api/v1/$symbol/positions/$ticket/partial",
            json.encodeToString(PartialRequest.serializer(), PartialRequest(fraction)),
        )
    )

    suspend fun protection(symbol: String, ticket: Long, stop: Double?, target: Double?) = call(
        mutating(
            "/api/v1/$symbol/positions/$ticket/protection",
            json.encodeToString(ProtectionRequest.serializer(), ProtectionRequest(stop, target)),
        )
    )

    suspend fun cancel(symbol: String, ticket: Long) =
        call(mutating("/api/v1/$symbol/orders/$ticket/cancel"))

    suspend fun flatten(symbol: String) = call(mutating("/api/v1/$symbol/flatten"))

    suspend fun pauseAuto(symbol: String) = call(mutating("/api/v1/$symbol/auto/pause"))

    suspend fun resumeAuto(symbol: String) = call(mutating("/api/v1/$symbol/auto/resume"))

    suspend fun lock(symbol: String) = call(mutating("/api/v1/$symbol/lock"))

    suspend fun unlock(symbol: String) = call(mutating("/api/v1/$symbol/unlock"))

    /** Account-wide stop: locks new entries and flattens every symbol. */
    suspend fun panic() = call(mutating("/api/v1/panic"))
}
