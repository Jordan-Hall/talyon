package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonPrimitive

/** One rule in the book. [rule] is opaque to the app: it is sent back unchanged. */
@Serializable
data class RuleLine(
    val rule: JsonObject,
    val text: String,
    @SerialName("free_until_ms") val freeUntilMs: Long = 0,
    /** The rule link by link (one line for a rule without steps). An older engine sends none: see [linkLines]. */
    val links: List<String> = emptyList(),
    /** Today's progress of a rule with steps; null for a rule without steps. */
    val progress: ChainProgress? = null,
) {
    val id: String get() = rule["id"]?.jsonPrimitive?.content ?: ""
    val linkLines: List<String> get() = links.ifEmpty { RulebookWords.links(text) }
}

/** How far a rule with steps has got today: [fired] links have happened; all start over at [resetsMs]. */
@Serializable
data class ChainProgress(
    val fired: Int = 0,
    @SerialName("fired_ms") val firedMs: List<Long> = emptyList(),
    @SerialName("resets_ms") val resetsMs: Long = 0,
)

/** A change waiting its 24 hours: [to] is null when the rule is coming off. */
@Serializable
data class RuleChange(
    val id: String,
    @SerialName("requested_ms") val requestedMs: Long = 0,
    @SerialName("effective_ms") val effectiveMs: Long = 0,
    val to: JsonObject? = null,
    val text: String? = null,
    val links: List<String>? = null,
)

@Serializable
data class RulebookView(
    val rules: List<RuleLine> = emptyList(),
    val pending: List<RuleChange> = emptyList(),
    @SerialName("now_ms") val nowMs: Long = 0,
)

/** One rule read from typed words: [sentence] is what was typed, [text] the fixed read-back. */
@Serializable
data class ReadRule(val sentence: String, val rule: JsonObject, val text: String)

@Serializable
data class RulebookReading(val rules: List<ReadRule> = emptyList(), val unread: List<String> = emptyList())

/** Fixed wording for the rulebook card. */
object RulebookWords {
    fun age(freeUntilMs: Long, nowMs: Long): String =
        if (nowMs < freeUntilMs) "Free to change for ${duration(freeUntilMs - nowMs)} more" else "Changes take 24 hours"

    fun waiting(change: RuleChange, nowMs: Long): String {
        val left = duration(change.effectiveMs - nowMs)
        return if (change.to == null) "Comes off in $left" else "Changes in $left to: ${change.text ?: ""}"
    }

    const val STARTS_OVER = "Starts over at the next trading day"

    /**
     * A read-back cut into its links, as the engine's `describe_links` words them: "A. Then, 1 more loss today: stop
     * all trading for the day. Then: close all trades" is "A", "1 more loss today: stop all trading for the day",
     * "Straight after: close all trades". A rule without steps is one link.
     */
    fun links(readBack: String): List<String> {
        val parts = readBack.split(". Then")
        return listOf(parts[0]) + parts.drop(1).map { p ->
            when {
                p.startsWith(", ") -> p.removePrefix(", ").replaceFirstChar { it.uppercaseChar() }
                p.startsWith(": ") -> "Straight after: " + p.removePrefix(": ")
                else -> p.trim()
            }
        }
    }

    /** Where a rule with steps stands today, under its links. */
    fun progress(p: ChainProgress, links: Int): String =
        if (p.fired <= 0) "No step reached today" else "Step ${minOf(p.fired, links)} of $links reached today"

    fun removeAsk(line: RuleLine, nowMs: Long): String =
        if (nowMs < line.freeUntilMs) "Remove this rule now?"
        else "This rule has been on for more than 24 hours, so removing it takes 24 hours. It stays in force until then."

    private fun duration(ms: Long): String {
        val minutes = maxOf(1L, (ms + 59_999) / 60_000)
        return if (minutes >= 60) "${minutes / 60} h ${minutes % 60} min" else "$minutes min"
    }
}
