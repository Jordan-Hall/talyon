package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** One line of the owner's rule status for an order not yet placed. */
@Serializable
data class TicketRuleLine(
    @SerialName("rule_id") val ruleId: String = "",
    val text: String = "",
    val status: String = "",
    val blocking: Boolean = false,
)

@Serializable
data class TicketRuleStatus(val lines: List<TicketRuleLine> = emptyList())

/** What the ticket shows above the confirm button: the engine's words, blocking lines flagged. */
object TicketRuleLines {
    data class Shown(val words: String, val blocking: Boolean)

    /** Lines worth showing: blank ones dropped, a repeated sentence shown once, blocking lines first. */
    fun shown(lines: List<TicketRuleLine>): List<Shown> =
        lines.filter { it.status.isNotBlank() }
            .map { Shown(it.status.trim(), it.blocking) }
            .distinct()
            .sortedByDescending { it.blocking }

    fun anyBlocking(lines: List<TicketRuleLine>): Boolean = lines.any { it.blocking }

    /** The side the engine reads: "buy" or "sell". */
    fun side(buy: Boolean): String = if (buy) "buy" else "sell"
}
