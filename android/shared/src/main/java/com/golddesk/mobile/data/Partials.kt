package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** A price at which part of a trade is closed by itself (gd-core partials.rs). */
@Serializable
data class PartialPoint(val price: Double = 0.0, @SerialName("close_pct") val closePct: Double = 50.0, val done: Boolean = false)

@Serializable
data class PartialPointsRequest(val points: List<PartialPoint> = emptyList(), @SerialName("breakeven_after_first") val breakevenAfterFirst: Boolean = false)

@Serializable
data class PartialPlan(
    val ticket: Long = 0,
    val points: List<PartialPoint> = emptyList(),
    @SerialName("base_volume") val baseVolume: Double = 0.0,
    @SerialName("breakeven_after_first") val breakevenAfterFirst: Boolean = false,
)

object PartialWords {
    private fun roundToTick(price: Double, spec: CoreSpec?): Double {
        val tick = spec?.tickSize?.takeIf { it > 0 && it.isFinite() } ?: return price
        return kotlin.math.round(price / tick) * tick
    }

    internal fun roundLots(raw: Double, spec: CoreSpec): Double {
        val step = spec.volumeStep.takeIf { it > 0 && it.isFinite() } ?: return raw
        return kotlin.math.round(raw / step) * step
    }

    /**
     * Lot-aware starting partial points: avoids suggesting a 25% point that
     * rounds below the broker's minimum lot (e.g. 25% of 0.02 = 0.005 < 0.01)
     * or leaves less than `volumeMin` running.
     */
    fun suggest(
        buy: Boolean,
        entry: Double,
        stop: Double,
        target: Double,
        pip: Double,
        volume: Double = 0.0,
        spec: CoreSpec? = null,
    ): List<PartialPoint> {
        val sign = if (buy) 1 else -1
        val reach = when {
            target > 0 && (target - entry) * sign > 0 -> kotlin.math.abs(target - entry)
            stop > 0 -> 3 * kotlin.math.abs(entry - stop)
            else -> 300 * pip
        }
        val p1 = roundToTick(entry + sign * reach / 3, spec)
        val p2 = roundToTick(entry + sign * reach * 2 / 3, spec)
        if (volume > 0 && spec != null && spec.volumeMin > 0) {
            val minLot = spec.volumeMin
            val maxClosable = (volume - minLot).coerceAtLeast(0.0)
            val maxSteps = kotlin.math.floor((maxClosable + 1e-12) / minLot).toInt()
            if (maxSteps <= 1) {
                return listOf(PartialPoint(p1, 50.0))
            }
            // Check whether default 50% + 25% works on this lot size; if not (e.g. 0.03 lots),
            // use two equal valid slices that each meet volumeMin and leave volumeMin running.
            val lot50 = roundLots(volume * 0.50, spec)
            val lot25 = roundLots(volume * 0.25, spec)
            if (lot50 < minLot - 1e-12 || lot25 < minLot - 1e-12 || volume - (lot50 + lot25) < minLot - 1e-12) {
                val slicePct = ((minLot / volume) * 100.0).let { kotlin.math.ceil(it / 5.0) * 5.0 }.coerceIn(5.0, 45.0)
                val lotSlice = roundLots(volume * slicePct / 100.0, spec)
                if (lotSlice >= minLot - 1e-12 && volume - 2 * lotSlice >= minLot - 1e-12) {
                    return listOf(PartialPoint(p1, slicePct), PartialPoint(p2, slicePct))
                }
                return listOf(PartialPoint(p1, 50.0))
            }
        }
        return listOf(PartialPoint(p1, 50.0), PartialPoint(p2, 25.0))
    }

    /** Why these points cannot be saved, or null (matches gd-core partials.rs checks). */
    fun problem(
        buy: Boolean,
        entry: Double,
        points: List<PartialPoint>,
        volume: Double = 0.0,
        spec: CoreSpec? = null,
    ): String? {
        if (points.isEmpty()) return "Add at least one point"
        val sign = if (buy) 1 else -1
        if (points.any { (it.price - entry) * sign <= 0 }) return "Each point sits on the profit side of the entry"
        if (points.any { it.closePct < 1 || it.closePct > 90 }) return "Close 1% to 90% at each point"
        if (points.sumOf { it.closePct } > 95) return "Leave at least 5% of the trade running"
        if (volume > 0 && spec != null && spec.volumeMin > 0) {
            val minLot = spec.volumeMin
            if (volume < 2 * minLot - 1e-12) {
                return "This trade is ${com.golddesk.mobile.trading.TradeMath.format(volume)} lots (broker minimum ${com.golddesk.mobile.trading.TradeMath.format(minLot)}) — partials need at least ${com.golddesk.mobile.trading.TradeMath.format(2 * minLot)} lots"
            }
            var closing = 0.0
            points.forEachIndexed { i, pt ->
                val lots = roundLots(volume * pt.closePct / 100.0, spec)
                if (lots < minLot - 1e-12) {
                    return "Point ${i + 1}: ${pt.closePct.toInt()}% of ${com.golddesk.mobile.trading.TradeMath.format(volume)} lots is under the broker's minimum (${com.golddesk.mobile.trading.TradeMath.format(minLot)} lots) — raise % or remove this point"
                }
                closing += lots
            }
            if (volume - closing < minLot - 1e-12) {
                return "These points leave less than ${com.golddesk.mobile.trading.TradeMath.format(minLot)} lots running — reduce % or remove a point"
            }
        }
        return null
    }
}
