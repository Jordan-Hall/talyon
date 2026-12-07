package com.golddesk.mobile.data

import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.round

data class QuickTradeDefaults(
    val mode: String = "lots",
    val lots: Double = 0.01,
    val riskPct: Double = 0.5,
    val riskCash: Double = 5.0,
    val distanceUnit: String = "pips",
    val stopDistance: Double = 50.0,
    val targetDistance: Double = 100.0,
) {
    val valid: Boolean get() = mode in listOf("lots", "percent", "cash") &&
        distanceUnit in listOf("pips", "price") &&
        listOf(lots, riskPct, riskCash, stopDistance).all { it.isFinite() && it > 0 } &&
        riskPct <= 100 && targetDistance.isFinite() && targetDistance >= 0
}

data class QuickTradePlan(val volume: Double, val stop: Double, val target: Double, val risk: Double, val error: String? = null)

/** Local estimate only. Rust revalidates the submitted order against broker state. */
fun quickTradePlan(defaults: QuickTradeDefaults, spec: CoreSpec?, equity: Double, entry: Double, buy: Boolean, attachProtection: Boolean): QuickTradePlan {
    fun invalid(reason: String) = QuickTradePlan(0.0, 0.0, 0.0, 0.0, reason)
    if (!defaults.valid) return invalid("Set valid trade defaults")
    if (spec == null || !listOf(spec.tickSize, spec.tickValue, spec.volumeMin, spec.volumeMax, spec.volumeStep, spec.pipSize, spec.point)
            .all { it.isFinite() && it > 0 } || spec.volumeMax < spec.volumeMin) return invalid("Waiting for broker specifications")
    if (!entry.isFinite() || entry <= 0) return invalid("Waiting for a current price")
    val unit = if (defaults.distanceUnit == "pips") spec.pipSize else 1.0
    val sign = if (buy) 1 else -1
    fun price(p: Double) = round(p / spec.tickSize) * spec.tickSize
    val stop = price(entry - sign * defaults.stopDistance * unit)
    val target = if (defaults.targetDistance > 0) price(entry + sign * defaults.targetDistance * unit) else 0.0
    val distance = (entry - stop) * sign
    if (attachProtection && (!stop.isFinite() || stop <= 0 || distance <= 0 || distance + 1e-9 < spec.stopsLevelPoints * spec.point))
        return invalid("Stop is inside the broker minimum distance")
    if (attachProtection && (!target.isFinite() || (defaults.targetDistance > 0 && (target <= 0 || (target - entry) * sign <= 0 ||
            (target - entry) * sign + 1e-9 < spec.stopsLevelPoints * spec.point)))) return invalid("Target is inside the broker minimum distance")
    val perLot = (if (attachProtection) abs(entry - stop) else defaults.stopDistance * unit) / spec.tickSize * spec.tickValue
    if (!perLot.isFinite() || perLot <= 0) return invalid("Set a valid reference price distance")
    val budget = if (defaults.mode == "percent") equity * defaults.riskPct / 100 else defaults.riskCash
    if (defaults.mode != "lots" && (!budget.isFinite() || budget <= 0)) return invalid("Waiting for account equity or a cash budget")
    val raw = if (defaults.mode == "lots") defaults.lots else budget / perLot
    val volume = floor(raw.coerceAtMost(spec.volumeMax) / spec.volumeStep + 1e-9) * spec.volumeStep
    if (!volume.isFinite() || volume + 1e-9 < spec.volumeMin) return invalid("Size is below the broker minimum; adjust lots or risk")
    val risk = perLot * volume
    if (!risk.isFinite()) return invalid("Cannot calculate cash risk from broker specifications")
    return QuickTradePlan(volume, if (attachProtection) stop else 0.0, if (attachProtection) target else 0.0, risk)
}
