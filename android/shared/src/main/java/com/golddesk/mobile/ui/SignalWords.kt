package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CorePending
import java.util.Locale

/**
 * What the desk did with a channel's message, in the owner's words. The
 * engine records its reasons as code names ("NotASignal", `Refused("…")`,
 * "duplicate_of_open_basket"); this turns each into a sentence that says what
 * happened and, where there is one, what to do about it.
 */
object SignalWords {
    /** The outcome as a mark and a word, so it never rests on colour. */
    fun outcome(outcome: String): String = when (outcome) {
        "placed" -> "✓ Traded"
        "managed" -> "↻ Updated a trade"
        "queued" -> "? Waiting for you"
        "failed" -> "✕ Failed"
        "withdrawn" -> "– Cancelled"
        "ignored" -> "○ Not traded"
        "uncertain" -> "! Not confirmed"
        "" -> "… Being read"
        else -> outcome.replaceFirstChar { it.uppercase() }
    }

    /** Why a message went no further, as a sentence. */
    fun reason(raw: String): String {
        val r = raw.trim()
        Regex("""^Refused\("(.*)"\)$""", RegexOption.DOT_MATCHES_ALL).find(r)?.let {
            return "Refused: " + it.groupValues[1].replace("\\\"", "\"").trimEnd('.') + "."
        }
        return when {
            r == "ChannelOff" -> "The channel is set to Off, so the desk only recorded it."
            r == "UnknownChannel" -> "The desk does not know this channel. Add it under Channels to trade it."
            r == "NotASignal" -> "No trade in this message: chat, results or commentary."
            r == "AlreadySeen" -> "This exact message was handled already."
            r == "NothingToManage" -> "An update for a trade the desk does not hold, usually one from before the channel was switched on."
            r == "TooManyOpen" -> "The channel already has as many trades open as it is allowed."
            r == "NotFollowingManagement" -> "The channel manages its own trades, and this one is set not to follow them."
            r == "signal_already_decided" -> "You had already answered this signal."
            r == "duplicate_of_open_basket" -> "The same call as a trade already open, so it was not placed twice."
            r.startsWith("prior_delivery_uncertain") -> "An earlier attempt may have reached the broker, so it was not sent again. Check MT5 before acting."
            r.startsWith("processing interrupted") -> "The desk was interrupted while handling it. Check MT5 before acting."
            r.isEmpty() -> ""
            else -> r.replace('_', ' ').replaceFirstChar { it.uppercase() }
        }
    }

    /**
     * A waiting signal as a sentence: "Buy gold at market, 3 entries" and the
     * risk in a second line that says plainly when the stop is the desk's own.
     */
    fun offer(p: CorePending): Pair<String, String> {
        val plan = p.plan
        val side = if (plan.side.lowercase(Locale.ROOT) == "sell") "Sell" else "Buy"
        val first = plan.legs.firstOrNull()?.entry?.takeIf { it > 0 }
        val at = first?.let { "at " + fmt(it) } ?: "at market"
        val legs = if (plan.legs.size > 1) ", ${plan.legs.size} entries" else ""
        val head = "$side ${marketName(plan.symbol)} $at$legs"
        val stop = if (plan.stop > 0) "Stop ${fmt(plan.stop)}" + (if (plan.stopAssumed) " (the channel gave none; this is the desk's)" else "") else "No stop"
        val targets = plan.targets.take(3).mapIndexed { i, t -> "TP${i + 1} ${fmt(t)}" }.joinToString(", ")
        val risk = if (plan.riskCash > 0) "risks ${fmt(plan.riskCash)}" + (if (plan.riskPct > 0) String.format(Locale.UK, " (%.1f%% of the account)", plan.riskPct) else "") + " if stopped" else null
        val budget = if (plan.overBudget) "more than your risk limit" else null
        return head to listOfNotNull(stop, targets.ifEmpty { null }, risk, budget).joinToString(" · ")
    }

    private fun fmt(v: Double) = String.format(Locale.UK, "%.2f", v)
}
