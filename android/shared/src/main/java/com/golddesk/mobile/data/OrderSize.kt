package com.golddesk.mobile.data

import com.golddesk.mobile.trading.TradeMath
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.round

/**
 * Whether a size can be sent as it was set. A size is never moved into the market's range: a price
 * typed as lots would become the largest order there is. It is refused, with the reason.
 * Only for new orders. Closing and reducing a trade do not come through here.
 */
object OrderSize {
    const val NOT_KNOWN = "This market’s size limits aren’t known yet, so your broker will check the size."

    /** A market the broker has not described: no money per tick and no size limits, rather than a guess at either. */
    fun undescribed(symbol: String) = CoreSpec(symbol = symbol, tickValue = 0.0, volumeMin = 0.0, volumeStep = 0.0, volumeMax = 0.0)

    fun limitsKnown(spec: CoreSpec): Boolean =
        listOf(spec.volumeMin, spec.volumeStep, spec.volumeMax).all { it.isFinite() && it > 0 } && spec.volumeMax >= spec.volumeMin

    /** Why [lots] cannot be sent, or null when it can. NaN is a box that does not hold a number; zero is an empty one. */
    fun problem(lots: Double, spec: CoreSpec): String? = when {
        !lots.isFinite() || lots < 0 -> "The size isn’t a number"
        lots == 0.0 -> "Enter a size in lots"
        !limitsKnown(spec) -> null
        lots > spec.volumeMax + SLACK -> "The most you can enter is ${words(spec.volumeMax)}"
        lots < spec.volumeMin - SLACK -> "The least you can enter is ${words(spec.volumeMin)}"
        abs(lots / spec.volumeStep - round(lots / spec.volumeStep)) > 1e-6 -> "The size must go up in steps of ${words(spec.volumeStep)}"
        else -> null
    }

    /**
     * A saved size that may never have been chosen. Until 1.3.7 a price typed as lots was saved as the market's
     * largest size, which can be sent, so one at the maximum is not used until it is set again. A size this large is
     * not trusted on any market: the account it was saved on may have had another maximum.
     */
    fun mayBeSpoiled(lots: Double, spec: CoreSpec?): Boolean = when {
        !lots.isFinite() || lots <= 0 -> false
        spec == null || !limitsKnown(spec) -> lots >= LARGE
        lots > spec.volumeMax + SLACK -> false // Refused by its own reason.
        else -> isMost(lots, spec) || lots >= LARGE
    }

    /** The largest size there is here. One tap may send it only once the trader has said so. */
    fun isMost(lots: Double, spec: CoreSpec): Boolean = limitsKnown(spec) && abs(lots - spec.volumeMax) <= SLACK

    fun spoiledWords(lots: Double, spec: CoreSpec?): String =
        "Your saved size was ${words(lots)}${if (spec != null && isMost(lots, spec)) ", the most this market allows" else ""}. Set it again to use it"

    /** What was typed in a lots box, for [problem]. */
    fun typed(text: String): Double = TypedNumber.read(text) ?: Double.NaN

    /** A size worked out from a risk: rounded down to the market's step, or refused when it falls outside the market's range. */
    data class ByRisk(val lots: Double, val problem: String?)

    /** [lossPerLot] is what one lot loses at the stop, so a risk that is too small can be told what the smallest size would risk. */
    fun byRisk(raw: Double, spec: CoreSpec, lossPerLot: Double, currency: String): ByRisk {
        if (!raw.isFinite() || raw <= 0) return ByRisk(0.0, null)
        if (!limitsKnown(spec)) return ByRisk(0.0, "This market’s size limits aren’t known yet, so it can’t be sized by risk. Enter lots instead")
        if (raw > spec.volumeMax + SLACK)
            return ByRisk(0.0, "That risk works out at ${words(floor(raw * 100) / 100)}. The most you can enter is ${words(spec.volumeMax)}")
        val lots = exact(floor(raw / spec.volumeStep + 1e-9) * spec.volumeStep)
        return if (lots < spec.volumeMin - SLACK) ByRisk(0.0, "That risk is too small. The smallest size, ${words(spec.volumeMin)}, would risk ${Money.format(lossPerLot * spec.volumeMin, currency)}")
        else ByRisk(lots, null)
    }

    /** Without the tail a sum in steps can leave, such as 0.30000000000000004. */
    fun exact(lots: Double): Double = round(lots * 1e8) / 1e8

    fun words(lots: Double): String = TradeMath.format(lots) + if (lots == 1.0) " lot" else " lots"

    private const val SLACK = 1e-9
    private const val LARGE = 50.0
}
