package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreSpec
import kotlin.math.abs
import kotlin.math.floor

/**
 * Interactive Chart-First Visual Execution Ghost Bracket:
 * Entry + SL + TP1 + optional TP2 dragged directly on the chart canvas, with
 * live risk ($ and % equity), auto-sized lots, R:R to TP1/TP2, and margin estimate.
 */
enum class BracketHandle { ENTRY, SL, TP1, TP2 }

data class BracketDraft(
    val isBuy: Boolean,
    val entry: Double,
    val sl: Double,
    val tp1: Double,
    val tp2: Double? = null,
    val riskPct: Double = 0.5,
    val partialClosePct: Double = 50.0,
    val moveBeAtTp1: Boolean = true,
) {
    /** Whether the order is a limit or stop relative to live market bid/ask. */
    fun orderKind(bid: Double, ask: Double, tolerance: Double = 0.0): String {
        val market = if (isBuy) ask else bid
        if (market > 0.0 && abs(entry - market) <= tolerance) return if (isBuy) "buy" else "sell"
        return when {
            isBuy && entry < ask -> "buy_limit"
            isBuy -> "buy_stop"
            entry > bid -> "sell_limit"
            else -> "sell_stop"
        }
    }

    fun withHandleMoved(handle: BracketHandle, price: Double): BracketDraft = when (handle) {
        BracketHandle.ENTRY -> copy(entry = price)
        BracketHandle.SL -> copy(sl = price)
        BracketHandle.TP1 -> copy(tp1 = price)
        BracketHandle.TP2 -> copy(tp2 = price)
    }

    /** Flip long <-> short symmetrically around entry. */
    fun flipped(): BracketDraft {
        val risk = abs(entry - sl)
        val r1 = abs(tp1 - entry)
        val r2 = tp2?.let { abs(it - entry) }
        val nextBuy = !isBuy
        return copy(
            isBuy = nextBuy,
            sl = if (nextBuy) entry - risk else entry + risk,
            tp1 = if (nextBuy) entry + r1 else entry - r1,
            tp2 = r2?.let { if (nextBuy) entry + it else entry - it },
        )
    }

    companion object {
        /** Build a clean default 1:2 / 1:3 bracket around [entry] using [atr] or pip distance. */
        fun around(isBuy: Boolean, entry: Double, atr: Double, spec: CoreSpec, riskPct: Double = 0.5): BracketDraft {
            val pip = spec.pipSize.takeIf { it > 0.0 } ?: 0.1
            val riskDist = (if (atr > 0.0) atr * 1.2 else pip * 30.0).coerceAtLeast(pip * 5.0)
            val sign = if (isBuy) 1.0 else -1.0
            val sl = snapTick(entry - sign * riskDist, spec.tickSize)
            val tp1 = snapTick(entry + sign * riskDist * 1.5, spec.tickSize)
            val tp2 = snapTick(entry + sign * riskDist * 3.0, spec.tickSize)
            return BracketDraft(isBuy = isBuy, entry = snapTick(entry, spec.tickSize), sl = sl, tp1 = tp1, tp2 = tp2, riskPct = riskPct)
        }

        private fun snapTick(price: Double, tick: Double): Double =
            if (tick > 0.0 && tick.isFinite()) kotlin.math.round(price / tick) * tick else price
    }
}

data class BracketMetrics(
    val valid: Boolean,
    val error: String?,
    val lots: Double,
    val riskCash: Double,
    val riskPctActual: Double,
    val riskPips: Double,
    val tp1Pips: Double,
    val tp2Pips: Double?,
    val rrTp1: Double,
    val rrTp2: Double?,
    val rewardTp1Cash: Double,
    val rewardTp2Cash: Double?,
    val estimatedMargin: Double,
)

object ChartBracketPlanner {
    fun evaluate(draft: BracketDraft, spec: CoreSpec, equity: Double): BracketMetrics {
        val pip = spec.pipSize.takeIf { it > 0.0 } ?: 0.1
        val tickSize = spec.tickSize.takeIf { it > 0.0 } ?: 0.01
        val tickVal = spec.tickValue.takeIf { it > 0.0 } ?: 1.0
        val sign = if (draft.isBuy) 1.0 else -1.0
        val slDist = (draft.entry - draft.sl) * sign
        val tp1Dist = (draft.tp1 - draft.entry) * sign
        val tp2Dist = draft.tp2?.let { (it - draft.entry) * sign }

        val err = when {
            draft.entry <= 0.0 -> "Entry price must be positive"
            slDist <= 0.0 -> if (draft.isBuy) "Stop must be below entry" else "Stop must be above entry"
            tp1Dist <= 0.0 -> if (draft.isBuy) "TP1 must be above entry" else "TP1 must be below entry"
            tp2Dist != null && tp2Dist <= tp1Dist -> "TP2 must be further than TP1"
            else -> null
        }

        val riskPrice = abs(draft.entry - draft.sl)
        val lossPerLot = if (tickSize > 0.0) (riskPrice / tickSize) * tickVal else 0.0
        val targetRiskCash = (equity.coerceAtLeast(0.0) * draft.riskPct / 100.0).coerceAtLeast(0.0)
        val step = spec.volumeStep.takeIf { it > 0.0 } ?: 0.01
        val minV = spec.volumeMin.takeIf { it > 0.0 } ?: 0.01
        val maxV = spec.volumeMax.takeIf { it > 0.0 } ?: 100.0
        val rawLots = if (lossPerLot > 1e-9 && targetRiskCash > 0.0) targetRiskCash / lossPerLot else minV
        val lots = (floor(rawLots / step) * step).coerceIn(minV, maxV)
        val actualRiskCash = lots * lossPerLot
        val actualRiskPct = if (equity > 0.0) actualRiskCash / equity * 100.0 else 0.0
        val rr1 = if (riskPrice > 1e-9) abs(draft.tp1 - draft.entry) / riskPrice else 0.0
        val rr2 = draft.tp2?.let { if (riskPrice > 1e-9) abs(it - draft.entry) / riskPrice else 0.0 }
        val reward1 = actualRiskCash * rr1
        val reward2 = rr2?.let { actualRiskCash * it }
        val margin = if (spec.marginPerLot > 0.0) lots * spec.marginPerLot else 0.0

        return BracketMetrics(
            valid = err == null,
            error = err,
            lots = lots,
            riskCash = actualRiskCash,
            riskPctActual = actualRiskPct,
            riskPips = riskPrice / pip,
            tp1Pips = abs(draft.tp1 - draft.entry) / pip,
            tp2Pips = draft.tp2?.let { abs(it - draft.entry) / pip },
            rrTp1 = rr1,
            rrTp2 = rr2,
            rewardTp1Cash = reward1,
            rewardTp2Cash = reward2,
            estimatedMargin = margin,
        )
    }
}
