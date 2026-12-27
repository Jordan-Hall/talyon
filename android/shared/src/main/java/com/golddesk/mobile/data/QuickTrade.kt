package com.golddesk.mobile.data

import kotlin.math.abs
import kotlin.math.round

data class QuickTradeDefaults(
    val mode: String = "lots",
    val lots: Double = 0.01,
    val riskPct: Double = 0.5,
    val riskCash: Double = 5.0,
    val distanceUnit: String = "pips",
    val stopDistance: Double = 50.0,
    val targetDistance: Double = 100.0,
    /** [lots] was set by the trader in a version that refuses what the market does not take. */
    val lotsSet: Boolean = false,
    /** The saved size that is not used until it is set again; [lots] is then zero. */
    val lotsWere: Double = 0.0,
) {
    val valid: Boolean get() = mode in listOf("lots", "percent", "cash") &&
        distanceUnit in listOf("pips", "price") &&
        listOf(riskPct, riskCash, stopDistance).all { it.isFinite() && it > 0 } &&
        lots.isFinite() && lots >= 0 && (lots > 0 || mode != "lots") &&
        riskPct <= 100 && targetDistance.isFinite() && targetDistance >= 0

    /** These as they may be used on [spec]'s market: without a saved size the old typing fault may have left. */
    fun forMarket(spec: CoreSpec?): QuickTradeDefaults =
        if (!lotsSet && OrderSize.mayBeSpoiled(lots, spec)) copy(lots = 0.0, lotsWere = lots) else this

    /** Why there is no size to use, in words, or null. */
    fun clearedWords(spec: CoreSpec?): String? = if (mode == "lots" && lots == 0.0 && lotsWere > 0) OrderSize.spoiledWords(lotsWere, spec) else null

    fun withLots(value: Double) = copy(lots = OrderSize.exact(value), lotsSet = true, lotsWere = 0.0)
}

/** Where the quick-trade size for a market is kept. Kept apart from [Prefs] so it can be tested off a phone. */
object QuickTradeStore {
    private val KEYS = listOf("mode", "unit", "lots", "lots_set", "risk_pct", "risk_cash", "sl", "tp")
    private fun prefix(symbol: String) = "quick_trade_${symbol}_"

    fun read(prefs: android.content.SharedPreferences, symbol: String, fallback: QuickTradeDefaults): QuickTradeDefaults {
        val p = prefix(symbol)
        fun number(key: String, fallback: Double) = prefs.getString(p + key, null)?.toDoubleOrNull() ?: fallback
        val own = prefs.getString(p + "lots", null)?.toDoubleOrNull()
        return QuickTradeDefaults(
            mode = prefs.getString(p + "mode", fallback.mode).orEmpty(),
            lots = own ?: fallback.lots, riskPct = number("risk_pct", fallback.riskPct), riskCash = number("risk_cash", fallback.riskCash),
            distanceUnit = prefs.getString(p + "unit", fallback.distanceUnit).orEmpty(),
            stopDistance = number("sl", fallback.stopDistance), targetDistance = number("tp", fallback.targetDistance),
            // No mark: it was saved before typed sizes were refused.
            lotsSet = if (own != null) prefs.getBoolean(p + "lots_set", false) else fallback.lotsSet,
        )
    }

    fun save(prefs: android.content.SharedPreferences, symbol: String, value: QuickTradeDefaults) {
        require(value.valid)
        val p = prefix(symbol)
        // A size that was cleared stays as it was, unmarked, so saving something else never makes it one to use.
        val cleared = value.lots == 0.0
        prefs.edit().putString(p + "mode", value.mode).putString(p + "unit", value.distanceUnit)
            .putString(p + "lots", (if (cleared) value.lotsWere else value.lots).toString()).putBoolean(p + "lots_set", value.lotsSet && !cleared)
            .putString(p + "risk_pct", value.riskPct.toString())
            .putString(p + "risk_cash", value.riskCash.toString()).putString(p + "sl", value.stopDistance.toString())
            .putString(p + "tp", value.targetDistance.toString()).apply()
    }

    fun clear(prefs: android.content.SharedPreferences, symbol: String) {
        val edit = prefs.edit()
        for (key in KEYS) edit.remove(prefix(symbol) + key)
        edit.apply()
    }

    private fun mostKey(symbol: String, lots: Double) = "most_size_ok_${symbol}_$lots"
    /** The trader has said, once, that one tap may send this market's largest size. */
    fun mostOk(prefs: android.content.SharedPreferences, symbol: String, lots: Double) = prefs.getBoolean(mostKey(symbol, lots), false)
    fun allowMost(prefs: android.content.SharedPreferences, symbol: String, lots: Double) = prefs.edit().putBoolean(mostKey(symbol, lots), true).apply()
}

data class QuickTradePlan(val volume: Double, val stop: Double, val target: Double, val risk: Double, val error: String? = null)

/** Local estimate only. Rust revalidates the submitted order against broker state. */
fun quickTradePlan(defaults: QuickTradeDefaults, spec: CoreSpec?, equity: Double, entry: Double, buy: Boolean, attachProtection: Boolean, currency: String = ""): QuickTradePlan {
    fun invalid(reason: String) = QuickTradePlan(0.0, 0.0, 0.0, 0.0, reason)
    defaults.forMarket(spec).let { d -> d.clearedWords(spec)?.let { return invalid(it) } }
    if (defaults.mode == "lots" && defaults.lots == 0.0) return invalid("Enter a size in lots")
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
    // Nothing between here and the order asks again with 1-click on, so a size outside the market's range is refused, not moved into it.
    val sized = if (defaults.mode == "lots") OrderSize.ByRisk(OrderSize.exact(raw), OrderSize.problem(raw, spec)) else OrderSize.byRisk(raw, spec, perLot, currency)
    sized.problem?.let { return invalid(it) }
    val volume = sized.lots
    if (!volume.isFinite() || volume <= 0) return invalid("Set a size for this market")
    val risk = perLot * volume
    if (!risk.isFinite()) return invalid("Cannot calculate cash risk from broker specifications")
    return QuickTradePlan(volume, if (attachProtection) stop else 0.0, if (attachProtection) target else 0.0, risk)
}
