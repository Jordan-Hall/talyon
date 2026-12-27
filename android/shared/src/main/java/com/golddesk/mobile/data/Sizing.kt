package com.golddesk.mobile.data

import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToLong

/** Broker-valid lot maths, pure so it is unit-tested. */
object Sizing {
    fun roundVolume(spec: CoreSpec, v: Double): Double {
        if (spec.volumeStep <= 0) return v
        val steps = floor(v / spec.volumeStep + 1e-9)
        val rounded = steps * spec.volumeStep
        val clamped = min(max(rounded, spec.volumeMin), max(spec.volumeMax, spec.volumeMin))
        return (clamped / spec.volumeStep).roundToLong() * spec.volumeStep
    }

    /** Lots so that `slPips` of adverse move costs `riskPct`% of equity; 0 when that is no size this market takes. */
    fun lotsForRisk(equity: Double, riskPct: Double, slPips: Double, spec: CoreSpec): Double {
        if (!equity.isFinite() || !riskPct.isFinite() || equity <= 0 || riskPct <= 0) return 0.0
        return lotsForCash(equity * riskPct / 100.0, slPips, spec)
    }

    fun lotsForCash(budget: Double, slPips: Double, spec: CoreSpec): Double {
        if (!listOf(budget, slPips, spec.volumeStep, spec.volumeMin, spec.volumeMax).all { it.isFinite() && it > 0 }) return 0.0
        val perLot = spec.pipValue(1.0) * slPips
        if (!perLot.isFinite() || perLot <= 0) return 0.0
        return OrderSize.byRisk(budget / perLot, spec, perLot, "").lots
    }

    /** Why [lotsForCash] gives no size, when it is the market's own limits that refuse it. */
    fun cashProblem(budget: Double, slPips: Double, spec: CoreSpec, currency: String): String? {
        val perLot = spec.pipValue(1.0) * slPips
        return if (budget > 0 && perLot.isFinite() && perLot > 0) OrderSize.byRisk(budget / perLot, spec, perLot, currency).problem else null
    }

    /**
     * A partial close is only possible when both the closed and the remaining
     * volume are a valid order: the broker rejects anything under volume_min,
     * so 0.01 lots cannot be split at all.
     */
    fun canSplit(spec: CoreSpec, volume: Double): Boolean =
        volume >= spec.volumeMin * 2 - 1e-9 && spec.volumeStep > 0

    /** Every volume you may close, leaving a valid remainder. */
    fun splitOptions(spec: CoreSpec, volume: Double): List<Double> {
        if (!canSplit(spec, volume)) return emptyList()
        val steps = ((volume - spec.volumeMin) / spec.volumeStep + 1e-9).toInt()
        return (1..steps).map { i -> ((spec.volumeMin + (i - 1) * spec.volumeStep) / spec.volumeStep).toLong() * spec.volumeStep }
            .filter { it >= spec.volumeMin - 1e-9 && volume - it >= spec.volumeMin - 1e-9 }
    }

    /**
     * Moving the stop to entry only helps once price has travelled past the
     * entry far enough for the broker to accept it (stops_level), and never
     * when the stop is already there or better.
     */
    fun breakevenAvailable(spec: CoreSpec, isBuy: Boolean, entry: Double, current: Double, sl: Double): Boolean {
        if (current <= 0) return false
        val minDistance = spec.stopsLevelPoints * spec.point
        val past = if (isBuy) current - entry else entry - current
        if (past <= minDistance) return false
        return if (isBuy) sl < entry - 1e-9 else sl > entry + 1e-9 || sl <= 0
    }

    fun riskCash(spec: CoreSpec, volume: Double, entry: Double, sl: Double): Double =
        if (sl <= 0 || volume <= 0) 0.0 else spec.pipValue(volume) * abs(entry - sl) / spec.pipSize

    fun pipsBetween(spec: CoreSpec, a: Double, b: Double): Double = abs(a - b) / spec.pipSize

    fun roundPrice(spec: CoreSpec, p: Double): Double {
        val f = Math.pow(10.0, spec.digits.toDouble())
        return Math.round(p * f) / f
    }

    /** SL/TP price from a pip distance on the correct side of the entry. */
    fun stopFromPips(spec: CoreSpec, entry: Double, pips: Double, buy: Boolean, isStopLoss: Boolean): Double {
        if (pips <= 0) return 0.0
        val sign = if (buy == isStopLoss) -1.0 else 1.0
        return roundPrice(spec, entry + sign * pips * spec.pipSize)
    }
}
