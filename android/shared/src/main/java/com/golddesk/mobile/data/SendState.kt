package com.golddesk.mobile.data

/**
 * Where one request to the broker stands, and the only words the app uses
 * for it. Nothing says "placed", "saved" or "done" until the broker has
 * answered with a ticket or a success code: an engine that queued the
 * request, an HTTP 200 without an outcome, or a timeout are not a broker
 * confirmation.
 *
 *  - [Sending]: on its way; nothing is known yet.
 *  - [Confirmed]: the broker said done (retcode done or placed), with its ticket when it gave one.
 *  - [Refused]: the broker or the engine said no, with the reason. Safe to change and try again.
 *  - [Unknown]: no answer either way (timeout, connection lost, engine marked it uncertain).
 *    The same request is checked again (its id makes a resend a replay); a new one is never sent.
 *  - [Saved]: kept by this phone's engine only (a scheduled breakeven); no broker order yet.
 */
sealed interface SendState {
    data object Idle : SendState
    data object Sending : SendState
    data class Confirmed(val ticket: Long?, val price: Double?) : SendState
    data class Refused(val reason: String) : SendState
    data class Unknown(val reason: String, val checking: Boolean = false) : SendState
    /** Kept by this phone's engine (a scheduled breakeven): nothing went to the broker yet. */
    data class Saved(val what: String) : SendState

    val busy: Boolean get() = this is Sending || (this as? Unknown)?.checking == true
    val settled: Boolean get() = this is Confirmed || this is Refused || this is Saved
    /** The request is finished and worked: the sheet offers Done. */
    val done: Boolean get() = this is Confirmed || this is Saved

    /** One line for the status strip. */
    fun words(paper: Boolean = false): String = when (this) {
        Idle -> ""
        Sending -> if (paper) "Sending to your paper account…" else "Sending to the broker…"
        is Confirmed -> if (paper) "Done on your paper account" else "Confirmed by the broker" + (ticket?.let { " · #$it" } ?: "")
        is Refused -> "Refused: $reason"
        is Unknown -> "Not confirmed yet — checking with ${if (paper) "your paper account" else "the broker"}. $reason".trimEnd()
        is Saved -> "Saved on this phone · $what"
    }

    companion object {
        /** The broker's answer, as the engine passed it on. */
        fun of(result: BrokerResult): SendState =
            if (result.ok) Confirmed(result.position ?: result.order ?: result.deal, result.price)
            else Refused(refusalWords(result.error, result.retcode))

        /**
         * A failed call. A 4xx that is not "uncertain" is a definite no from the
         * engine (nothing reached the broker); everything else may have arrived.
         */
        fun of(error: Throwable, askedAgain: Boolean = false): SendState {
            val core = error as? CoreError
            // Asking about an order already sent, from another account: that says nothing about the order.
            if (askedAgain && core?.error == AccountInUse.REFUSED) return Unknown("Switch back to the account it was sent on to check it.")
            return if (core != null && core.code in 400..499 && core.error != "uncertain")
                Refused(refusalWords(core.detail.ifBlank { core.error }, null))
            else Unknown(error.message?.let { "($it)" }.orEmpty())
        }

        /**
         * An earlier order's outcome is not known yet (supervision's
         * `unresolved_entry`): every new entry on the account waits until it
         * is settled, which the engine does by itself within about 10 minutes.
         */
        const val UNRESOLVED_ENTRY = "an earlier order is not confirmed yet. New trades are paused until it is settled, " +
            "within about 10 minutes. Check your trades, or tap Check again on the banner."
        /** The engine settled an order in doubt as never received by the broker. */
        const val NEVER_ARRIVED = "it never reached the broker, so nothing was placed."

        /** The broker's or engine's reason in a sentence a trader reads. */
        fun refusalWords(error: String, retcode: Int?): String {
            val e = error.lowercase()
            return when {
                "not_armed" in e -> "trading is switched off on this phone. Turn it on in Engine."
                "unresolved_entry" in e -> UNRESOLVED_ENTRY
                e.startsWith("not at the broker") -> NEVER_ARRIVED
                "market_closed" in e || "market closed" in e -> "the market is closed."
                "no_money" in e || "not enough money" in e -> "not enough free margin."
                "invalid_stops" in e || "invalid stops" in e -> "the stop or target is too close to the price."
                "price_changed" in e || "requote" in e -> "the price moved. Try again."
                "stale" in e -> "the price feed is stale. Wait for a fresh quote."
                error.isNotBlank() -> error + (retcode?.let { " (code $it)" } ?: "")
                retcode != null -> "broker code $retcode"
                else -> "no reason given"
            }
        }
    }
}
