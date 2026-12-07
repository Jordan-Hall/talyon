package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Interactive Bar Replay Practice Simulator:
 * - Supports speeds 1x, 2x, 5x, 10x, 20x
 * - Market & Limit/Stop bracket orders with SL, TP1 (partial + optional auto-BE), and TP2
 * - Tracks simulated account equity curve, R-multiples, win rate, max drawdown,
 *   and a Rulebook adherence score (stop present, risk <= maxRiskPct, daily loss cap).
 */
data class SimOrder(
    val id: Int,
    val isBuy: Boolean,
    val entryPrice: Double,
    val sl: Double,
    val tp1: Double,
    val tp2: Double? = null,
    val partialPct: Double = 50.0,
    val moveBeAtTp1: Boolean = true,
    val lots: Double = 0.10,
    val riskCash: Double = 100.0,
    val isPending: Boolean = false,
    val openTime: Long = 0L,
    val tp1Hit: Boolean = false,
    val remainingFraction: Double = 1.0,
    val initialRiskDist: Double = abs(entryPrice - sl),
)

data class SimClosedTrade(
    val id: Int,
    val isBuy: Boolean,
    val entry: Double,
    val exit: Double,
    val openTime: Long,
    val closeTime: Long,
    val pnlCash: Double,
    val rMultiple: Double,
    val reason: String,
    val ruleViolations: List<String> = emptyList(),
)

data class ReplayPracticeStats(
    val balance: Double,
    val equity: Double,
    val totalTrades: Int,
    val winRatePct: Double,
    val avgR: Double,
    val maxDrawdownPct: Double,
    val ruleAdherencePct: Double,
    val equityCurve: List<Double>,
    val propStatus: String = "Active",
    val profitTargetPct: Double = 8.0,
)

data class BarReplaySession(
    val active: Boolean = false,
    val playing: Boolean = false,
    val speed: Int = 1,
    val bars: List<CoreBar> = emptyList(),
    val cursor: Int = 0,
    val startBalance: Double = 10_000.0,
    val balance: Double = 10_000.0,
    val maxRiskPct: Double = 1.0,
    val dailyLossLimitPct: Double = 3.0,
    val pipValuePerLot: Double = 10.0,
    val pipSize: Double = 0.1,
    val nextOrderId: Int = 1,
    val openOrders: List<SimOrder> = emptyList(),
    val closedTrades: List<SimClosedTrade> = emptyList(),
    val equityCurve: List<Double> = listOf(10_000.0),
    val totalRuleChecks: Int = 0,
    val passedRuleChecks: Int = 0,
) {
    val visibleBars: List<CoreBar> get() = if (!active || bars.isEmpty()) bars else bars.take(cursor.coerceIn(1, bars.size))
    val currentBar: CoreBar? get() = visibleBars.lastOrNull()
    val atEnd: Boolean get() = active && cursor >= bars.size
    val intervalMs: Long get() = (1000L / speed.coerceIn(1, 20)).coerceAtLeast(50L)

    val floatingPnl: Double get() {
        val px = currentBar?.close ?: return 0.0
        return openOrders.filter { !it.isPending }.sumOf { o ->
            val diff = if (o.isBuy) px - o.entryPrice else o.entryPrice - px
            val pips = if (pipSize > 0.0) diff / pipSize else 0.0
            pips * pipValuePerLot * o.lots * o.remainingFraction
        }
    }

    val equity: Double get() = balance + floatingPnl

    fun stats(): ReplayPracticeStats {
        val wins = closedTrades.count { it.pnlCash > 0.0 }
        val wr = if (closedTrades.isEmpty()) 0.0 else wins * 100.0 / closedTrades.size
        val avgR = if (closedTrades.isEmpty()) 0.0 else closedTrades.sumOf { it.rMultiple } / closedTrades.size
        var peak = startBalance
        var maxDd = 0.0
        for (eq in equityCurve) {
            if (eq > peak) peak = eq
            if (peak > 0.0) maxDd = max(maxDd, (peak - eq) / peak * 100.0)
        }
        val adherence = if (totalRuleChecks == 0) 100.0 else passedRuleChecks * 100.0 / totalRuleChecks
        val gainPct = if (startBalance > 0.0) (equity - startBalance) / startBalance * 100.0 else 0.0
        val propStatus = when {
            maxDd >= dailyLossLimitPct * 2.0 -> "Breached DD"
            gainPct >= 8.0 -> "Target Passed"
            else -> String.format(java.util.Locale.UK, "%+.1f%% / 8%%", gainPct)
        }
        return ReplayPracticeStats(
            balance = balance,
            equity = equity,
            totalTrades = closedTrades.size,
            winRatePct = wr,
            avgR = avgR,
            maxDrawdownPct = maxDd,
            ruleAdherencePct = adherence,
            equityCurve = equityCurve,
            propStatus = propStatus,
        )
    }

    fun start(allBars: List<CoreBar>, startAt: Int = (allBars.size / 2).coerceAtLeast(20).coerceAtMost(allBars.size)): BarReplaySession =
        copy(
            active = true,
            playing = false,
            bars = allBars,
            cursor = startAt.coerceIn(1, allBars.size.coerceAtLeast(1)),
            balance = startBalance,
            openOrders = emptyList(),
            closedTrades = emptyList(),
            equityCurve = listOf(startBalance),
            totalRuleChecks = 0,
            passedRuleChecks = 0,
            nextOrderId = 1,
        )

    fun withSpeed(nextSpeed: Int): BarReplaySession = copy(speed = if (nextSpeed in SPEEDS) nextSpeed else speed)

    fun placeMarket(isBuy: Boolean, sl: Double, tp1: Double, tp2: Double? = null, riskPct: Double = 0.5): BarReplaySession {
        val bar = currentBar ?: return this
        return addOrder(isBuy, bar.close, sl, tp1, tp2, riskPct, isPending = false, openTime = bar.time)
    }

    fun placePending(isBuy: Boolean, entry: Double, sl: Double, tp1: Double, tp2: Double? = null, riskPct: Double = 0.5): BarReplaySession {
        val bar = currentBar ?: return this
        return addOrder(isBuy, entry, sl, tp1, tp2, riskPct, isPending = true, openTime = bar.time)
    }

    private fun addOrder(isBuy: Boolean, entry: Double, sl: Double, tp1: Double, tp2: Double?, riskPct: Double, isPending: Boolean, openTime: Long): BarReplaySession {
        val riskDist = abs(entry - sl)
        val hasValidStop = if (isBuy) sl in 0.00001..<entry else sl > entry
        val riskCash = (balance * riskPct / 100.0).coerceAtLeast(1.0)
        val riskPips = if (pipSize > 0.0) riskDist / pipSize else 10.0
        val lots = if (riskPips > 0.0 && pipValuePerLot > 0.0) (riskCash / (riskPips * pipValuePerLot)).coerceIn(0.01, 50.0) else 0.01
        val checks = 2
        val passed = (if (hasValidStop) 1 else 0) + (if (riskPct <= maxRiskPct + 1e-6) 1 else 0)
        val ord = SimOrder(
            id = nextOrderId,
            isBuy = isBuy,
            entryPrice = entry,
            sl = sl,
            tp1 = tp1,
            tp2 = tp2,
            lots = lots,
            riskCash = riskCash,
            isPending = isPending,
            openTime = openTime,
            initialRiskDist = riskDist.coerceAtLeast(pipSize),
        )
        return copy(
            nextOrderId = nextOrderId + 1,
            openOrders = openOrders + ord,
            totalRuleChecks = totalRuleChecks + checks,
            passedRuleChecks = passedRuleChecks + passed,
        )
    }

    fun closeAllAtMarket(): BarReplaySession {
        val bar = currentBar ?: return this
        var bal = balance
        val newClosed = closedTrades.toMutableList()
        for (o in openOrders) {
            if (o.isPending) continue
            val pnl = pnlFor(o, bar.close, o.remainingFraction)
            bal += pnl
            val r = if (o.riskCash > 0.0) pnl / o.riskCash else 0.0
            newClosed += SimClosedTrade(o.id, o.isBuy, o.entryPrice, bar.close, o.openTime, bar.time, pnl, r, "Manual close")
        }
        return copy(balance = bal, openOrders = emptyList(), closedTrades = newClosed, equityCurve = equityCurve + bal)
    }

    /** Advance one candle and evaluate pending fills, SL, TP1 partials, auto-BE, and TP2. */
    fun stepForward(): BarReplaySession {
        if (!active || cursor >= bars.size) return copy(playing = false)
        val nextCursor = cursor + 1
        val bar = bars[nextCursor - 1]
        var bal = balance
        val remaining = mutableListOf<SimOrder>()
        val closed = closedTrades.toMutableList()

        for (raw in openOrders) {
            var o = raw
            if (o.isPending) {
                if (o.entryPrice in bar.low..bar.high) {
                    o = o.copy(isPending = false, openTime = bar.time)
                } else {
                    remaining += o
                    continue
                }
            }
            // Conservative tie-break: check stop before target when both hit inside one bar.
            val slHit = if (o.isBuy) bar.low <= o.sl else bar.high >= o.sl
            if (slHit) {
                val pnl = pnlFor(o, o.sl, o.remainingFraction)
                bal += pnl
                val r = if (o.riskCash > 0.0) pnl / o.riskCash else 0.0
                closed += SimClosedTrade(o.id, o.isBuy, o.entryPrice, o.sl, o.openTime, bar.time, pnl, r, if (o.tp1Hit) "BE/Trail stop" else "Stop loss")
                continue
            }
            if (!o.tp1Hit) {
                val tp1Hit = if (o.isBuy) bar.high >= o.tp1 else bar.low <= o.tp1
                if (tp1Hit) {
                    if (o.tp2 == null || o.partialPct >= 99.9) {
                        val pnl = pnlFor(o, o.tp1, o.remainingFraction)
                        bal += pnl
                        val r = if (o.riskCash > 0.0) pnl / o.riskCash else 0.0
                        closed += SimClosedTrade(o.id, o.isBuy, o.entryPrice, o.tp1, o.openTime, bar.time, pnl, r, "TP1")
                        continue
                    } else {
                        val frac = (o.partialPct / 100.0).coerceIn(0.1, 0.9) * o.remainingFraction
                        val pnl = pnlFor(o, o.tp1, frac)
                        bal += pnl
                        val r = if (o.riskCash > 0.0) pnl / o.riskCash else 0.0
                        closed += SimClosedTrade(o.id, o.isBuy, o.entryPrice, o.tp1, o.openTime, bar.time, pnl, r, "TP1 partial")
                        o = o.copy(
                            tp1Hit = true,
                            remainingFraction = (o.remainingFraction - frac).coerceAtLeast(0.05),
                            sl = if (o.moveBeAtTp1) o.entryPrice else o.sl,
                        )
                    }
                }
            }
            val tp2 = o.tp2
            if (tp2 != null) {
                val tp2Hit = if (o.isBuy) bar.high >= tp2 else bar.low <= tp2
                if (tp2Hit) {
                    val pnl = pnlFor(o, tp2, o.remainingFraction)
                    bal += pnl
                    val r = if (o.riskCash > 0.0) pnl / o.riskCash else 0.0
                    closed += SimClosedTrade(o.id, o.isBuy, o.entryPrice, tp2, o.openTime, bar.time, pnl, r, "TP2")
                    continue
                }
            }
            remaining += o
        }

        val next = copy(
            cursor = nextCursor,
            playing = playing && nextCursor < bars.size,
            balance = bal,
            openOrders = remaining,
            closedTrades = closed,
        )
        return next.copy(equityCurve = (equityCurve + next.equity).takeLast(300))
    }

    private fun pnlFor(o: SimOrder, exitPrice: Double, fraction: Double): Double {
        val diff = if (o.isBuy) exitPrice - o.entryPrice else o.entryPrice - exitPrice
        val pips = if (pipSize > 0.0) diff / pipSize else 0.0
        return pips * pipValuePerLot * o.lots * fraction
    }

    companion object {
        val SPEEDS = listOf(1, 2, 5, 10, 20)
    }
}
