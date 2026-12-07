package com.golddesk.mobile.ui

/** How much of the day's loss limit is used, in money. */
object LossGuard {
    /** The day's loss so far against the limit; [usedPct] is 0 to 1. */
    data class Guard(val usedPct: Float, val used: Double, val limit: Double)

    /**
     * [today] is the change since the day started (negative is a loss),
     * [equity] now, [limitPct] the limit as a percentage of the day's starting
     * equity. Null when the limit is off or the day's start is unknown.
     */
    fun guard(today: Double?, equity: Double, limitPct: Double): Guard? {
        if (limitPct <= 0 || today == null || equity <= 0) return null
        val start = equity - today
        if (start <= 0) return null
        val limit = start * limitPct / 100
        val used = (-today).coerceAtLeast(0.0)
        return Guard((used / limit).coerceIn(0.0, 1.0).toFloat(), used, limit)
    }
}
