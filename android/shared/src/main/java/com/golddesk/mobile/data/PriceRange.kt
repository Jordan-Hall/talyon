package com.golddesk.mobile.data

import com.golddesk.mobile.chart.ChartShown
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Where price is likely to end up after [hours] the market is open (gd-core price_range.rs). On the way it goes further. */
@Serializable
data class PriceRange(
    val symbol: String = "",
    val timeframe: String = "",
    val hours: Int = 0,
    /** The last close, and when it was. */
    val price: Double = 0.0,
    val at: Long = 0,
    @SerialName("half_50") val half50: Double = 0.0,
    @SerialName("half_80") val half80: Double = 0.0,
    @SerialName("half_95") val half95: Double = 0.0,
    @SerialName("crosses_close") val crossesClose: Boolean = false,
)

@Serializable
data class NoRange(val hours: Int = 0, val why: String = "")

@Serializable
data class PriceRanges(
    val on: Boolean = false,
    val ranges: List<PriceRange> = emptyList(),
    val missing: List<NoRange> = emptyList(),
    /** What it is and what it cannot know. */
    val about: String = "",
)

/** A plain warning beside a stop (gd-core stop_warning.rs). It never holds an order back. */
@Serializable
data class StopWarning(val id: String = "", val text: String = "")

@Serializable
data class StopWarnings(val warnings: List<StopWarning> = emptyList()) {
    companion object {
        /** The one line a ticket shows: the most serious the person has not turned off. */
        fun first(all: List<StopWarning>, off: Set<String>): StopWarning? = all.firstOrNull { ChartShown.WARN + it.id !in off && it.text.isNotBlank() }
    }
}

/** One more question before a size far above the usual, or above what the account can carry (gd-core size_question.rs). */
@Serializable
data class SizeQuestion(val question: String? = null)

/** The engine's answer about a size: what to ask, or nothing. */
class SizeAnswer(val question: String?) {
    companion object {
        /** It did not answer. A reviewed order goes all the same; one tap asks instead. */
        val UNKNOWN = SizeAnswer("The size could not be checked against your usual one.")
    }
}
