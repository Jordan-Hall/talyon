package com.golddesk.mobile.data

import com.golddesk.mobile.trading.TradeMath
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

@Serializable
data class MobileAccount(val login: Long, val server: String, val currency: String) {
    fun json() = buildJsonObject { put("login", login); put("server", server); put("currency", currency) }
    companion object { fun from(s: CoreState) = MobileAccount(s.login, s.server, s.currency) }
}
@Serializable
data class LowAccountStrategy(
    val id: String, val name: String,
    @SerialName("strategy_enabled") val strategyEnabled: Boolean,
    val enabled: Boolean, val eligible: Boolean,
    @SerialName("threshold_cash") val thresholdCash: Double, val currency: String,
)
@Serializable
data class LowAccountOverrides(val account: MobileAccount, val equity: Double, val strategies: List<LowAccountStrategy>)

/** Immutable version the user reviewed; P&L is display-only and never a precondition. */
@Serializable
data class ManagedTrade(
    val ticket: Long, val symbol: String, val direction: String, val volume: Double,
    val entry: Double, val sl: Double, val tp: Double, val pending: Boolean,
    val stopLimit: Double = 0.0, val expiry: Long = 0, val comment: String = "", val net: Double = 0.0,
    val swapAndCommission: Double = 0.0,
) {
    val buy: Boolean get() = direction.startsWith("buy")
    fun version() = buildJsonObject {
        put("symbol", symbol); put("direction", direction); put("volume", volume)
        put("entry", entry); put("sl", sl); put("tp", tp); put("stop_limit", stopLimit); put("expiry", expiry)
    }
    fun request(account: MobileAccount, id: String, operation: JsonObject) = buildJsonObject {
        put("mutation_id", id); put("account", account.json()); put("ticket", ticket)
        put("expected", version()); put("operation", operation)
    }
    /**
     * The `edit` operation, as gd-core accepts it. A pending order may drop its
     * stop or target (0 means none). A filled position keeps any it has: gd-core
     * refuses to take one off (`filled_position_keeps_stop_and_target`), so the
     * Remove switches do not apply and a cleared box is an error, not "none".
     * One it never had may stay empty: it was placed without it.
     */
    fun editOperation(sl: String, tp: String, entry: String, removeSl: Boolean, removeTp: Boolean, tick: Double) = buildJsonObject {
        put("action", "edit")
        if (pending) {
            put("sl", TradeMath.price(sl, tick, removeSl || sl.isBlank() && this@ManagedTrade.sl <= 0))
            put("tp", TradeMath.price(tp, tick, removeTp || tp.isBlank() && this@ManagedTrade.tp <= 0))
            put("entry", TradeMath.price(entry, tick, false))
        } else {
            require(sl.isNotBlank() || this@ManagedTrade.sl <= 0) { "Enter a stop. This box moves the stop; it does not take it off." }
            require(tp.isNotBlank() || this@ManagedTrade.tp <= 0) { "Enter a target. This box moves the target; it does not take it off." }
            put("sl", if (sl.isBlank()) 0.0 else TradeMath.price(sl, tick, false))
            put("tp", if (tp.isBlank()) 0.0 else TradeMath.price(tp, tick, false))
        }
    }
    companion object {
        fun from(p: CorePosition) = ManagedTrade(p.ticket, p.symbol, p.side, p.volume, p.priceOpen, p.sl, p.tp, false, comment = p.comment, net = p.net, swapAndCommission = p.swap + p.commission)
        fun from(o: CoreOrder) = ManagedTrade(o.ticket, o.symbol, o.kind, o.volume, o.price, o.sl, o.tp, true, o.stopLimit, o.expiry, o.comment)
    }
}
fun CoreSpec.tradeLimits() = TradeMath.Limits(tickSize, volumeMin, volumeStep, volumeMax,
    stopsLevelPoints.coerceAtLeast(0) * point, freezeLevelPoints.coerceAtLeast(0) * point)
fun CoreState.findTrade(ticket: Long, pending: Boolean): ManagedTrade? =
    if (pending) orders.find { it.ticket == ticket }?.let { ManagedTrade.from(it) }
    else positions.find { it.ticket == ticket }?.let { ManagedTrade.from(it) }
