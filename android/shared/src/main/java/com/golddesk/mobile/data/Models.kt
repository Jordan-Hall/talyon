package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * Wire types for the desk's mobile API.
 *
 * Every field the server may omit is nullable or defaulted: a symbol whose
 * bridge state is unreadable comes back with only `symbol`, `connected` and an
 * `error`, so a strict model would fail to parse exactly when something is
 * already wrong and the trader most needs to see it.
 */

@Serializable
data class Status(
    @SerialName("server_time") val serverTime: String = "",
    val symbols: Map<String, SymbolState> = emptyMap(),
    @SerialName("recent_commands") val recentCommands: List<CommandRecord> = emptyList(),
)

@Serializable
data class SymbolState(
    val symbol: String = "",
    val connected: Boolean = false,
    val error: String? = null,
    @SerialName("heartbeat_age_seconds") val heartbeatAgeSeconds: Double? = null,
    val bid: Double = 0.0,
    val ask: Double = 0.0,
    val spread: Double = 0.0,
    val account: Account = Account(),
    val positions: List<Position> = emptyList(),
    val orders: List<Order> = emptyList(),
    val capabilities: List<String> = emptyList(),
    @SerialName("auto_entries_paused") val autoEntriesPaused: Boolean = false,
    @SerialName("new_entries_locked") val newEntriesLocked: Boolean = false,
    @SerialName("strategy_id") val strategyId: String = "",
    @SerialName("ml_mode") val mlMode: String = "off",
)

@Serializable
data class Account(
    val currency: String = "",
    val balance: Double? = null,
    val equity: Double? = null,
    @SerialName("daily_realized_pnl") val dailyRealizedPnl: Double? = null,
)

@Serializable
data class Position(
    val ticket: Long = 0,
    @SerialName("order_ticket") val orderTicket: Long? = null,
    val symbol: String = "",
    val side: String = "",
    val volume: Double = 0.0,
    @SerialName("entry_price") val entryPrice: Double = 0.0,
    @SerialName("stop_loss") val stopLoss: Double = 0.0,
    @SerialName("take_profit") val takeProfit: Double = 0.0,
    val profit: Double? = null,
    @SerialName("r_value") val rValue: Double? = null,
    val comment: String = "",
)

@Serializable
data class Order(
    val ticket: Long = 0,
    val symbol: String = "",
    val side: String = "",
    val volume: Double = 0.0,
    val price: Double = 0.0,
    @SerialName("stop_loss") val stopLoss: Double = 0.0,
    @SerialName("take_profit") val takeProfit: Double = 0.0,
    val comment: String = "",
)

@Serializable
data class CommandRecord(
    val id: String = "",
    val symbol: String = "",
    val action: String = "",
    val status: String = "",
    val result: String? = null,
)

/** Mirrors the server's TradeRequest. */
@Serializable
data class TradeRequest(
    val symbol: String,
    val side: String,
    @SerialName("order_type") val orderType: String = "market",
    @SerialName("risk_pct") val riskPct: Double,
    @SerialName("stop_loss") val stopLoss: Double,
    @SerialName("take_profit") val takeProfit: Double = 0.0,
    @SerialName("entry_price") val entryPrice: Double? = null,
    @SerialName("preview_token") val previewToken: String? = null,
)

/**
 * The server prices and risk-checks the trade, then signs the result. The token
 * binds that quote to a snapshot, so submitting it is the only way to place a
 * trade at a price the desk actually agreed to.
 */
@Serializable
data class TradePreview(
    @SerialName("preview_token") val previewToken: String = "",
    val symbol: String = "",
    @SerialName("snapshot_seq") val snapshotSeq: Long = 0,
    @SerialName("quote_ts") val quoteTs: Double = 0.0,
    val bid: Double = 0.0,
    val ask: Double = 0.0,
    val volume: Double = 0.0,
    @SerialName("risk_cash") val riskCash: Double = 0.0,
    @SerialName("portfolio_risk_cash") val portfolioRiskCash: Double = 0.0,
    val equity: Double = 0.0,
)

@Serializable
data class PartialRequest(val fraction: Double)

@Serializable
data class ProtectionRequest(
    @SerialName("stop_loss") val stopLoss: Double? = null,
    @SerialName("take_profit") val takeProfit: Double? = null,
)
