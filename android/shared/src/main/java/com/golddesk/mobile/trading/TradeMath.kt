package com.golddesk.mobile.trading

import java.math.BigDecimal
import java.math.RoundingMode

/** Pure Kotlin validation used by the native trade editor and JVM contract tests. */
object TradeMath {
    data class Limits(val tick: Double, val minimum: Double, val step: Double, val maximum: Double,
                      val stopsDistance: Double = 0.0, val freezeDistance: Double = 0.0)
    data class Split(val close: Double, val remaining: Double, val actualPercent: Double)
    data class Breakeven(val price: Double, val available: Boolean, val explanation: String)

    private fun decimal(value: Double): BigDecimal {
        require(value.isFinite()) { "A finite number is required" }
        return BigDecimal.valueOf(value)
    }
    fun valid(limits: Limits): Boolean = listOf(limits.tick, limits.minimum, limits.step, limits.maximum).all { it.isFinite() && it > 0 } &&
        limits.maximum >= limits.minimum && listOf(limits.stopsDistance, limits.freezeDistance).all { it.isFinite() && it >= 0 }

    fun format(value: Double): String = decimal(value).stripTrailingZeros().toPlainString()

    /** Decimal comma is accepted, grouping and scientific notation are not. Blank is not zero. */
    fun parse(text: String, allowZero: Boolean = false): Double {
        val raw = text.trim()
        require(Regex("[0-9]+([.,][0-9]+)?").matches(raw)) { "Enter a price or volume; blank does not remove protection" }
        val value = raw.replace(',', '.').toDoubleOrNull()
        require(value != null && value.isFinite() && if (allowZero) value >= 0 else value > 0) { "Enter a valid positive number" }
        return value
    }
    fun onGrid(value: Double, step: Double): Boolean {
        if (!value.isFinite() || !step.isFinite() || step <= 0) return false
        val units = value / step
        return units.isFinite() && kotlin.math.abs(units - kotlin.math.round(units)) < 1e-7
    }
    fun price(text: String, tick: Double, removed: Boolean): Double {
        if (removed) return 0.0
        val value = parse(text)
        require(onGrid(value, tick)) { "Price must use increments of ${format(tick)}" }
        return value
    }
    fun split(volume: Double, requested: Double, limits: Limits): Split {
        require(valid(limits) && volume.isFinite() && volume > 0 && requested.isFinite()) { "Broker lot constraints are unavailable" }
        val remaining = decimal(volume).subtract(decimal(requested)).toDouble()
        require(requested >= limits.minimum - 1e-9 && requested <= limits.maximum + 1e-9) { "Close at least ${format(limits.minimum)} lots" }
        require(remaining >= limits.minimum - 1e-9) { "Leave at least ${format(limits.minimum)} lots; use Close trade to exit fully" }
        require(onGrid(requested, limits.step) && onGrid(remaining, limits.step)) { "Both parts must use ${format(limits.step)} lot increments" }
        return Split(requested, remaining, requested / volume * 100)
    }
    fun fraction(volume: Double, percent: Int, limits: Limits): Split? {
        if (!valid(limits) || !volume.isFinite() || volume <= 0 || percent !in 1..99) return null
        val requested = decimal(volume).multiply(BigDecimal(percent)).divide(BigDecimal(100))
            .divide(decimal(limits.step), 0, RoundingMode.FLOOR).multiply(decimal(limits.step)).toDouble()
        return runCatching { split(volume, requested, limits) }.getOrNull()
    }
    fun breakeven(buy: Boolean, entry: Double, currentStop: Double, bid: Double, ask: Double, limits: Limits): Breakeven {
        if (!valid(limits) || !entry.isFinite() || entry <= 0 || !currentStop.isFinite()) return Breakeven(0.0, false, "Broker price constraints are unavailable")
        val price = decimal(entry).divide(decimal(limits.tick), 0, if (buy) RoundingMode.CEILING else RoundingMode.FLOOR)
            .multiply(decimal(limits.tick)).toDouble()
        val sign = if (buy) 1 else -1
        if (currentStop > 0 && (price - currentStop) * sign <= 0) return Breakeven(price, false, "Stop already at or beyond entry")
        if (!bid.isFinite() || !ask.isFinite() || bid <= 0 || ask < bid) return Breakeven(price, false, "Waiting for a valid quote")
        val liquidation = if (buy) bid else ask
        val gap = (liquidation - price) * sign
        if (gap <= 0 || gap + 1e-9 < limits.stopsDistance || (limits.freezeDistance > 0 && gap <= limits.freezeDistance + 1e-9)) {
            return Breakeven(price, false, "Price must move beyond entry and the broker stop distance")
        }
        if (limits.freezeDistance > 0 && currentStop > 0 && kotlin.math.abs(liquidation - currentStop) <= limits.freezeDistance + 1e-9) {
            return Breakeven(price, false, "Existing stop is inside the broker freeze distance")
        }
        return Breakeven(price, true, "Move SL to entry; fees, financing and slippage are not covered")
    }
    fun fresh(now: Long, quoteTime: Long, maximumAge: Long): Boolean =
        quoteTime > 0 && maximumAge > 0 && now - quoteTime in -5000L..maximumAge
}
