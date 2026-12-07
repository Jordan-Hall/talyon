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
     * stop or target (0 means none). A filled position may not: gd-core refuses
     * a zero stop or target on one (`filled_position_keeps_stop_and_target`,
     * SL/TP always at the broker), so for a position both are real prices and
     * the Remove switches do not apply. A position with no target needs one
     * before its stop can move; blank never becomes zero.
     */
    fun editOperation(sl: String, tp: String, entry: String, removeSl: Boolean, removeTp: Boolean, tick: Double) = buildJsonObject {
        put("action", "edit")
        if (pending) {
            put("sl", TradeMath.price(sl, tick, removeSl))
            put("tp", TradeMath.price(tp, tick, removeTp))
            put("entry", TradeMath.price(entry, tick, false))
        } else {
            require(sl.isNotBlank()) { "Set a stop. A position changed from the phone always keeps a stop at the broker." }
            require(tp.isNotBlank()) { "Set a target as well. The app changes a position's stop only when the position also has a target at the broker." }
            put("sl", TradeMath.price(sl, tick, false))
            put("tp", TradeMath.price(tp, tick, false))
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
