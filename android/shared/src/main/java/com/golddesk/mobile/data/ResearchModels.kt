package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class SignalSource(val kind: String,
    @SerialName("hub_id") val hubId: String = "",
    @SerialName("tenant_id") val tenantId: String = "",
    @SerialName("member_id") val memberId: Long = 0)

/** Visibility never alters the journal or receipt identity. Null entitlements fail closed. */
fun signalHistoryVisible(message: SourceMessage, hubEnabled: Boolean,
    current: SignalSource?, entitled: Set<Long>?): Boolean = when (message.source?.kind) {
    null -> !hubEnabled || current != null
    "private_telegram" -> true
    "hub" -> current != null && current == message.source && entitled?.contains(message.channelId) == true
    else -> false
}

@Serializable
data class SourceMessage(
    val source: SignalSource? = null,
    @SerialName("channel_id") val channelId: Long = 0,
    val channel: String = "",
    @SerialName("message_id") val messageId: Long = 0,
    @SerialName("reply_to") val replyTo: Long? = null,
    val edited: Boolean = false,
    val text: String = "",
)
@Serializable
data class SignalRecord(val id: Long, @SerialName("received_ms") val receivedMs: Long,
    val message: SourceMessage, val result: JsonObject)

@Serializable
data class PerformanceScore(
    val source: String = "", val label: String = "", val symbol: String = "",
    val closed: Int = 0, val wins: Int = 0, val losses: Int = 0, val incomplete: Int = 0, val open: Int = 0,
    val net: Double = 0.0, val commission: Double = 0.0, val swap: Double = 0.0, val floating: Double = 0.0,
    val expectancy: Double? = null,
    @SerialName("profit_factor") val profitFactor: Double? = null,
    @SerialName("cash_drawdown") val cashDrawdown: Double = 0.0,
)
@Serializable
data class PerformanceReport(val scores: List<PerformanceScore> = emptyList(), val coverage: String = "",
    @SerialName("unmatched_deals") val unmatchedDeals: Int = 0,
    @SerialName("invalid_deals") val invalidDeals: Int = 0)

@Serializable
data class TelegramChat(val id: Long, val title: String)

@Serializable
data class TelegramStatus(val running: Boolean = false, val authorization: String = "stopped",
    val connection: String = "", val error: String? = null,
    /** `tg://login?token=…` while Telegram waits for another device to confirm. */
    @SerialName("qr_link") val qrLink: String? = null,
    @SerialName("request_pending") val requestPending: Boolean = false,
    @SerialName("retry_after_ms") val retryAfterMs: Long = 0,
    val received: Long = 0, val historical: Long = 0, val unsupported: Long = 0,
    val chats: List<TelegramChat> = emptyList(),
    @SerialName("user_id") val userId: Long? = null,
    @SerialName("user_name") val userName: String? = null)
