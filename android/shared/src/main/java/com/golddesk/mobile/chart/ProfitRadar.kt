package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CalendarReading
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.Markup
import kotlin.math.abs

/**
 * Live Structure & Profit-Protection Radar:
 * Watches open trades for opposing CHoCH/MSS structure shifts, liquidity sweeps,
 * or imminent high-impact news (< 15 min) and proposes a safe swing-trail stop
 * or 50% bank action without interrupting the chart.
 */
enum class RadarSeverity { CAUTION, ALERT }

data class RadarSignal(
    val ticket: Long,
    val symbol: String,
    val severity: RadarSeverity,
    val headline: String,
    val detail: String,
    val suggestedSwingStop: Double?,
    val canBankHalf: Boolean,
)

object ProfitRadar {
    private const val NEWS_WINDOW_MS = 15 * 60_000L

    fun analyze(
        positions: List<CorePosition>,
        markup: Markup?,
        news: List<CalendarReading>,
        spec: CoreSpec,
        nowMs: Long,
        symbolFilter: String? = null,
    ): List<RadarSignal> {
        val out = mutableListOf<RadarSignal>()
        val pip = spec.pipSize.takeIf { it > 0.0 } ?: 0.1
        val tick = spec.tickSize.takeIf { it > 0.0 } ?: 0.01
        val targets = if (symbolFilter == null) positions else positions.filter { it.symbol.equals(symbolFilter, ignoreCase = true) }

        val soonNews = news
            .filter { !it.released && it.importance.equals("high", ignoreCase = true) }
            .map { it to ((it.timestamp * 1000.0).toLong() - nowMs) }
            .filter { (_, ms) -> ms in 0L..NEWS_WINDOW_MS }
            .minByOrNull { it.second }

        val latestBreak = markup?.structure?.maxByOrNull { it.time }
        val swings = markup?.swings.orEmpty().sortedByDescending { it.time }

        for (p in targets) {
            val canHalf = p.volume >= (spec.volumeMin.takeIf { it > 0.0 } ?: 0.01) * 2.0
            val swingStop = suggestSwingStop(p, swings, pip, tick)

            // 1. Imminent high-impact macro news (< 15 min)
            if (soonNews != null) {
                val (ev, msLeft) = soonNews
                val mins = (msLeft / 60_000L).coerceAtLeast(1L)
                out += RadarSignal(
                    ticket = p.ticket,
                    symbol = p.symbol,
                    severity = RadarSeverity.ALERT,
                    headline = "${ev.name} in ${mins}m",
                    detail = "High-impact release ahead while ${if (p.isBuy) "Buy" else "Sell"} #${p.ticket} is open. Consider trailing behind structure or banking 50%.",
                    suggestedSwingStop = swingStop,
                    canBankHalf = canHalf,
                )
                continue
            }

            // 2. Opposing market structure shift (CHoCH / MSS) against an open trade
            if (latestBreak != null && latestBreak.time >= p.timeOpen) {
                val kind = latestBreak.kind.uppercase()
                val opposing = (p.isBuy && !latestBreak.bullish) || (!p.isBuy && latestBreak.bullish)
                val isShift = "CHOCH" in kind || "MSS" in kind
                if (opposing && isShift) {
                    out += RadarSignal(
                        ticket = p.ticket,
                        symbol = p.symbol,
                        severity = if (p.net > 0.0) RadarSeverity.ALERT else RadarSeverity.CAUTION,
                        headline = "Opposing $kind ${if (!latestBreak.bullish) "▼" else "▲"}",
                        detail = "Live structure shifted against ${if (p.isBuy) "Buy" else "Sell"} #${p.ticket}. Protect open gains.",
                        suggestedSwingStop = swingStop,
                        canBankHalf = canHalf && p.net > 0.0,
                    )
                }
            }
        }
        return out
    }

    private fun suggestSwingStop(
        p: CorePosition,
        swingsDesc: List<com.golddesk.mobile.data.Swing>,
        pip: Double,
        tick: Double,
    ): Double? {
        val buffer = pip * 3.0
        val candidate = if (p.isBuy) {
            swingsDesc.firstOrNull { !it.high }?.price?.minus(buffer)
        } else {
            swingsDesc.firstOrNull { it.high }?.price?.plus(buffer)
        } ?: return null
        val rounded = if (tick > 0.0) kotlin.math.round(candidate / tick) * tick else candidate
        // Only suggest if it genuinely tightens risk compared to current stop
        val tighter = when {
            p.sl <= 0.0 -> true
            p.isBuy -> rounded > p.sl + tick
            else -> rounded < p.sl - tick
        }
        return rounded.takeIf { tighter && abs(rounded - p.priceOpen) < p.priceOpen * 0.25 }
    }
}
