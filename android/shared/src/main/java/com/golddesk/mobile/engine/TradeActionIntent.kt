package com.golddesk.mobile.engine

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonPrimitive

/** A "Close…" or "Breakeven…" button on a position-opened notification: which trade, and which of the two. */
internal data class TradeActionRequest(val ticket: Long, val symbol: String, val action: String, val engineKey: String = "")

/**
 * The notification's two action buttons and what they open: the app's one
 * trade confirmation. Nothing is sent from the notification itself. Pure, so
 * the extras and the words are unit-tested without Android.
 */
internal object TradeActionIntent {
    const val EXTRA_TICKET = "open_trade_ticket"
    const val EXTRA_SYMBOL = "open_trade_symbol"
    const val EXTRA_ENGINE_KEY = "open_trade_engine_key"
    const val EXTRA_ACTION = "open_trade_action"
    const val CLOSE = "close"
    const val BREAKEVEN = "breakeven"
    val ACTIONS = listOf(CLOSE, BREAKEVEN)

    /** The extras back into a request; null unless all three are real and the action is one of ours. */
    fun parse(ticket: Long, symbol: String?, action: String?): TradeActionRequest? {
        if (ticket <= 0L || symbol.isNullOrBlank() || action !in ACTIONS) return null
        return TradeActionRequest(ticket, symbol, action!!)
    }

    /** The ticket in a position_opened event's data, whether the engine wrote it as a whole or a decimal number. */
    fun ticketOf(data: JsonObject): Long? =
        data["ticket"]?.jsonPrimitive?.doubleOrNull?.takeIf { it.isFinite() && it >= 1.0 }?.toLong()

    /** One request code per ticket and action, so two trades' buttons never share a PendingIntent. */
    fun requestCode(ticket: Long, action: String): Int =
        (600_000 + ((ticket * 2 + if (action == BREAKEVEN) 1 else 0) and 0xFFFFF)).toInt()

    fun buttonLabel(action: String): String = if (action == BREAKEVEN) "Breakeven…" else "Close…"

    /** The confirm button's words in the sheet this opens. */
    fun confirmLabel(action: String): String = if (action == BREAKEVEN) "Move stop to breakeven" else "Close this trade"

    /** Said plainly when the trade is no longer open by the time the button is tapped. */
    fun closedWords(request: TradeActionRequest): String =
        "Trade #${request.ticket} on ${request.symbol} is already closed. Nothing was sent."
}
