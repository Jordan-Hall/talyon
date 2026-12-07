package com.golddesk.mobile.trading

import kotlin.math.abs
import kotlin.math.round

/**
 * What a stop or a target means for one open trade, in the three units a
 * trader reads: pips, times the risk (R) and account money. Pure, so the
 * manage sheet's live readouts are tested on the JVM.
 *
 * Sign convention: a level on the profitable side of entry is positive, one
 * on the losing side negative, whichever way the trade faces.
 */
data class LevelMath(
    val buy: Boolean,
    val entry: Double,
    val volume: Double,
    val tickSize: Double,
    val tickValue: Double,
    val pipSize: Double,
) {
    val usable: Boolean get() = listOf(entry, volume, tickSize, tickValue, pipSize).all { it.isFinite() && it > 0 }

    private fun signedMove(price: Double) = (price - entry) * if (buy) 1 else -1

    /** Pips from entry to [price]; positive on the winning side. */
    fun pips(price: Double): Double = if (!usable || price <= 0) 0.0 else signedMove(price) / pipSize

    /** Account money if the trade closed at [price]; positive is a gain. */
    fun money(price: Double): Double = if (!usable || price <= 0) 0.0 else signedMove(price) / tickSize * tickValue * volume

    /** [price] as a multiple of the risk to [stop]; null when there is no risk to measure against. */
    fun r(price: Double, stop: Double): Double? {
        if (!usable || price <= 0 || stop <= 0) return null
        val risk = -signedMove(stop)
        if (risk <= 0) return null
        return signedMove(price) / risk
    }

    /** The loss if [stop] is hit; zero when the stop already locks profit or is missing. */
    fun lossAtStop(stop: Double): Double = if (stop <= 0) 0.0 else (-money(stop)).coerceAtLeast(0.0)

    /** The level [pipsAway] pips from entry on the winning (+) or losing (−) side, on the tick grid. */
    fun priceAtPips(pipsAway: Double): Double = snap(entry + pipsAway * pipSize * if (buy) 1 else -1)

    /** [price] rounded to the nearest tick. */
    fun snap(price: Double): Double {
        if (tickSize <= 0 || !price.isFinite()) return price
        val ticks = round(price / tickSize)
        // Kill the binary noise (0.1 + 0.2) so the field shows what was meant.
        return java.math.BigDecimal.valueOf(ticks).multiply(java.math.BigDecimal.valueOf(tickSize)).toDouble()
    }

    /** One step of a ± button: one pip (one tick if the pip is unknown). */
    fun step(): Double = if (pipSize > 0) pipSize else tickSize

    /** True when [price] sits on the protective side of entry for a stop (below for a buy, above for a sell). */
    fun stopOnLossSide(price: Double): Boolean = signedMove(price) < 0

    companion object {
        /** "−35.6 pips", "+97 pips": one decimal under ten pips' worth of precision, a true minus. */
        fun pipsWords(p: Double): String {
            val v = if (abs(p) >= 100) "%.0f".format(java.util.Locale.UK, abs(p)) else "%.1f".format(java.util.Locale.UK, abs(p))
            val sign = when { p > 0.04 -> "+"; p < -0.04 -> "−"; else -> "" }
            return "$sign$v pips"
        }
        /** "1.0R", "−0.5R"; "—" when there is no stop to measure against. */
        fun rWords(r: Double?): String {
            if (r == null || !r.isFinite()) return "—"
            val sign = if (r < -0.04) "−" else ""
            return "$sign${"%.1f".format(java.util.Locale.UK, abs(r))}R"
        }
    }
}
