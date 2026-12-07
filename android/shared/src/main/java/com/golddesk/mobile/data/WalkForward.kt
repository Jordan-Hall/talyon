package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** One window of a walk-forward test: trades closed, won and lost, and what they netted. */
@Serializable
data class WalkForwardSummary(
    val closed: Int = 0,
    val wins: Int = 0,
    val losses: Int = 0,
    val net: Double = 0.0,
    val expectancy: Double? = null,
    @SerialName("profit_factor") val profitFactor: Double? = null,
)

/**
 * What `POST /strategies/:id/walkforward` answers: the evidence now saved on the
 * strategy ([training] is where it was chosen, [holdout] the later candles it
 * had never seen), and whether the Quality gate would let it trade ([passed],
 * with the [reason] when not).
 */
@Serializable
data class WalkForward(
    val training: WalkForwardSummary = WalkForwardSummary(),
    val holdout: WalkForwardSummary = WalkForwardSummary(),
    val passed: Boolean = false,
    val reason: String? = null,
)
