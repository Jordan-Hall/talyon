package com.golddesk.mobile.hub

import java.util.Locale
import kotlin.math.abs
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** How the AI's own calls on the hub turned out, losses included (`GET /v1/ai/record`). */
@Serializable
data class AiRecord(
    val total: AiTally = AiTally(),
    val groups: List<AiGroup> = emptyList(),
    val open: List<AiCall> = emptyList(),
    val finished: List<AiCall> = emptyList(),
    @SerialName("sweep_minutes") val sweepMinutes: Int = 0,
    @SerialName("swept_markets") val sweptMarkets: List<String> = emptyList(),
)

@Serializable
data class AiTally(
    val calls: Int = 0,
    val finished: Int = 0,
    val won: Int = 0,
    val lost: Int = 0,
    @SerialName("win_rate") val winRate: Double? = null,
    @SerialName("net_r") val netR: Double = 0.0,
    @SerialName("average_r") val averageR: Double? = null,
    @SerialName("profit_factor") val profitFactor: Double? = null,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("worst_losing_run") val worstLosingRun: Int = 0,
    val verdict: String = "",
) {
    fun figures(): List<Pair<String, String>> = listOf(
        "Finished" to "$finished of $calls",
        "Won / lost" to "$won / $lost",
        "Won" to (winRate?.let { String.format(Locale.US, "%.0f%%", it * 100) } ?: "—"),
        "Total" to inR(netR),
        "Average call" to (averageR?.let { inR(it, 2) } ?: "—"),
        "Profit factor" to (profitFactor?.let { String.format(Locale.US, "%.2f", it) } ?: "—"),
        "Deepest fall" to String.format(Locale.US, "%.1fR", maxDrawdownR),
        "Most losses in a row" to "$worstLosingRun",
    )
}

@Serializable
data class AiGroup(
    val symbol: String = "",
    @SerialName("made_by") val madeBy: String = "",
    val won: Int = 0,
    val lost: Int = 0,
    @SerialName("net_r") val netR: Double = 0.0,
    val verdict: String = "",
    val withdrawn: Boolean = false,
) {
    /** "a rule, since withdrawn": what made these calls. */
    val by: String get() = (if (madeBy == "rule") "a rule" else madeBy) + if (withdrawn) ", since withdrawn" else ""
    val words: String get() = "$won won, $lost lost, total ${inR(netR)}. $verdict"
}

@Serializable
data class AiCall(
    val symbol: String = "",
    val side: String = "",
    val entry: Double = 0.0,
    val stop: Double = 0.0,
    val target: Double = 0.0,
    val state: String = "",
    val r: Double? = null,
    @SerialName("made_by") val madeBy: String = "",
    val withdrawn: Boolean = false,
) {
    val title: String get() = "${if (side == "buy") "▲ Buy" else "▼ Sell"} $symbol${r?.let { ": ${inR(it)}" }.orEmpty()}"
    val ended: String get() = when (state) {
        "open" -> "Still open"
        "target" -> "Reached its target"
        "stop" -> "Hit its stop"
        "time" -> "Ran out of time"
        else -> "Not known: the price feed stopped"
    } + if (withdrawn) ". Called by ${if (madeBy == "rule") "a rule" else madeBy}, since withdrawn" else ""
}

internal fun inR(v: Double, places: Int = 1): String {
    val n = String.format(Locale.US, "%.${places}f", abs(v))
    val sign = if (n.none { it in '1'..'9' }) "" else if (v > 0) "+" else "−"
    return "$sign${n}R"
}
