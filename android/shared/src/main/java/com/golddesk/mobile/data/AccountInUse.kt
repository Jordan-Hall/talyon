package com.golddesk.mobile.data

import kotlinx.coroutines.flow.Flow

/**
 * The account the trader has chosen to trade on, for the whole app. It is read
 * at the moment an order leaves, under the same lock a switch takes: a switch
 * waits for an order that is out, and an order that comes after a switch is
 * refused. So nothing drawn for one account can reach another.
 */
object AccountInUse {
    /** The MT5 account; which one is the engine's own business and is checked there. */
    const val MT5 = "mt5"
    const val REFUSED = "other_account"

    private var current = MT5
    private var out = 0

    val key: String @Synchronized get() = current
    val onPaper: Boolean get() = key != MT5

    /** False while an order or change is on its way: the account stays as it is until that is answered. */
    @Synchronized
    fun switchTo(next: String): Boolean {
        if (next == current) return true
        if (out > 0) return false
        current = next
        return true
    }

    /** An order for [account] is leaving now. Refuses it when another account is in use. */
    @Synchronized
    fun begin(account: String) {
        if (account != current) throw CoreError(409, REFUSED, if (account == MT5)
            "You are using a paper account now, and this was for your MT5 account. Nothing was sent. Switch back to MT5 to send it."
        else "This was for a paper account you are not using now. Nothing was sent.")
        out++
    }

    @Synchronized
    fun end() { if (out > 0) out-- }

    /**
     * The requests a person's own tap makes that change trades at the account.
     * Signals and strategies have their own requests and stay with MT5.
     */
    fun byHand(method: String, path: String): Boolean = method != "GET" && (
        path == "/mutate" || path == "/one-click" || path == "/execution/trade-action" ||
            path.startsWith("/orders/") || path.startsWith("/positions/") && !path.endsWith("/trail-preview") || path.startsWith("/trade-groups"))
}

/**
 * Answers what an engine would for an account no engine holds (a paper one).
 * A request it does not know is refused in words, never passed on.
 */
interface LocalDesk {
    /** "paper-hub:12" or "paper-phone:1". */
    val key: String
    /** "Practice, a paper account. Pretend money": said on every order. */
    val words: String
    val name: String
    suspend fun answer(method: String, pathAndQuery: String, body: String?): String
    fun events(): Flow<CoreEvent>
}
