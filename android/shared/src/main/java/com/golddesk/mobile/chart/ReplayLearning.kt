package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Pure point-in-time chart context & post-trade replay learning engine:
 *   - Point-in-time EMA 20 / EMA 50 & daily-anchored VWAP (strictly computed up to cursor, zero lookahead)
 *   - Trade heat (MAE) vs peak run (MFE) & exit capture %
 *   - Post-exit continuation ("left on table") vs avoided reversal
 *   - Stop-hunt detection (stopped out, then reversed strongly in original direction)
 *   - Missed setups in the same window with exact candle index to jump & inspect
 */
object ReplayLearning {

    data class MissedSetup(
        val index: Int,
        val time: Long,
        val kind: String,
        val bullish: Boolean,
        val price: Double,
        val followThroughPts: Double,
        val label: String,
    )

    data class Summary(
        val maePts: Double,
        val mfePts: Double,
        val exitCapturePct: Double,
        val leftOnTablePts: Double,
        val avoidedReversalPts: Double,
        val possibleStopHunt: Boolean,
        val stopHuntReversalPts: Double,
        val lesson: String,
        val missedSetups: List<MissedSetup>,
    )

    /** EMA computed strictly up to [limit] bars (NaN where fewer than [period] bars exist). */
    fun emaSeries(bars: List<CoreBar>, limit: Int, period: Int): DoubleArray {
        val n = min(bars.size, limit)
        val out = DoubleArray(n) { Double.NaN }
        if (n < period || period < 1) return out
        val k = 2.0 / (period + 1)
        var sum = 0.0
        for (i in 0 until period) sum += bars[i].close
        var ema = sum / period
        out[period - 1] = ema
        for (i in period until n) {
            ema = bars[i].close * k + ema * (1.0 - k)
            out[i] = ema
        }
        return out
    }

    /** Daily-anchored VWAP computed strictly up to [limit] bars. */
    fun sessionVwapSeries(bars: List<CoreBar>, limit: Int): DoubleArray {
        val n = min(bars.size, limit)
        val out = DoubleArray(n)
        var curDay = Long.MIN_VALUE
        var pvSum = 0.0
        var vSum = 0.0
        for (i in 0 until n) {
            val b = bars[i]
            val day = Math.floorDiv(b.time, 86_400L)
            if (day != curDay) {
                curDay = day
                pvSum = 0.0
                vSum = 0.0
            }
            val typical = (b.high + b.low + b.close) / 3.0
            val vol = if (b.volume > 0.0) b.volume else max(1e-6, b.high - b.low)
            pvSum += typical * vol
            vSum += vol
            out[i] = if (vSum > 0.0) pvSum / vSum else typical
        }
        return out
    }

    private fun estimateAtr(bars: List<CoreBar>, upTo: Int, period: Int = 14): Double {
        val end = min(bars.size - 1, upTo)
        if (end < 0) return 0.0
        val start = max(0, end - period + 1)
        var sum = 0.0
        var count = 0
        for (i in start..end) {
            val b = bars[i]
            val prev = if (i > 0) bars[i - 1].close else b.open
            val tr = max(b.high - b.low, max(abs(b.high - prev), abs(b.low - prev)))
            sum += tr
            count++
        }
        return if (count > 0) sum / count else 0.0
    }

    fun analyze(
        bars: List<CoreBar>,
        review: TradeReview,
        entryIndex: Int?,
        exitIndex: Int?,
        events: List<MarketStructureEvent>,
    ): Summary? {
        if (bars.isEmpty() || entryIndex == null || entryIndex !in bars.indices) return null
        val endIdx = if (exitIndex != null && exitIndex >= entryIndex) min(exitIndex, bars.lastIndex) else bars.lastIndex
        val dir = if (review.isBuy) 1.0 else -1.0
        val entry = review.entry
        val exitPx = review.exit ?: bars[endIdx].close

        var mae = 0.0
        var mfe = 0.0
        for (i in entryIndex..endIdx) {
            val b = bars[i]
            if (review.isBuy) {
                mae = max(mae, max(0.0, entry - b.low))
                mfe = max(mfe, max(0.0, b.high - entry))
            } else {
                mae = max(mae, max(0.0, b.high - entry))
                mfe = max(mfe, max(0.0, entry - b.low))
            }
        }
        val realized = (exitPx - entry) * dir
        val capture = if (mfe > 1e-9) ((realized / mfe) * 100.0).coerceIn(0.0, 100.0) else 0.0

        var leftOnTable = 0.0
        var avoidedReversal = 0.0
        var postBestFromEntry = 0.0
        val postEnd = min(bars.lastIndex, endIdx + 30)
        for (i in (endIdx + 1)..postEnd) {
            val b = bars[i]
            if (review.isBuy) {
                leftOnTable = max(leftOnTable, max(0.0, b.high - exitPx))
                avoidedReversal = max(avoidedReversal, max(0.0, exitPx - b.low))
                postBestFromEntry = max(postBestFromEntry, max(0.0, b.high - entry))
            } else {
                leftOnTable = max(leftOnTable, max(0.0, exitPx - b.low))
                avoidedReversal = max(avoidedReversal, max(0.0, b.high - exitPx))
                postBestFromEntry = max(postBestFromEntry, max(0.0, entry - b.low))
            }
        }

        val atr = max(1e-6, estimateAtr(bars, endIdx))
        val lost = review.net?.let { it < 0.0 } ?: (realized < 0.0)
        val stopHunt = lost && postBestFromEntry >= max(atr * 1.2, mae * 1.25)

        val missed = ArrayList<MissedSetup>()
        for (ev in events) {
            val k = ev.kind.lowercase()
            if (k != "bos" && k != "choch" && k != "order_block") continue
            val idx = ev.knownAt
            if (idx !in 0..(bars.lastIndex - 4)) continue
            if (idx in max(0, entryIndex - 2)..(endIdx + 1)) continue
            val startPx = bars[idx].close
            val lookEnd = min(bars.lastIndex, idx + 15)
            val bull = ev.direction.equals("bullish", ignoreCase = true)
            var bestMove = 0.0
            for (j in (idx + 1)..lookEnd) {
                val b = bars[j]
                val move = if (bull) b.high - startPx else startPx - b.low
                if (move > bestMove) bestMove = move
            }
            if (bestMove >= atr * 1.5) {
                val kindLabel = when (k) {
                    "bos" -> "Break of structure"
                    "choch" -> "Change of character"
                    else -> "Order block"
                }
                missed += MissedSetup(
                    index = idx,
                    time = bars[idx].time,
                    kind = k,
                    bullish = bull,
                    price = startPx,
                    followThroughPts = bestMove,
                    label = "${if (bull) "▲ Buy" else "▼ Sell"} $kindLabel",
                )
            }
        }
        val topMissed = missed.sortedByDescending { it.followThroughPts }.take(3)

        val lesson = when {
            stopHunt -> String.format(
                java.util.Locale.UK,
                "Stop-hunt check: after closing at a loss, price moved +%.2f pts in your direction.",
                postBestFromEntry,
            )
            !lost && leftOnTable > max(atr * 1.2, abs(realized) * 0.6) -> String.format(
                java.util.Locale.UK,
                "Left on the table: price continued +%.2f pts past your exit. A partial runner could have captured more.",
                leftOnTable,
            )
            !lost && avoidedReversal > atr -> String.format(
                java.util.Locale.UK,
                "Well-timed exit: captured %.0f%% of peak move before price reversed %.2f pts against you.",
                capture, avoidedReversal,
            )
            lost && mfe >= atr * 1.2 -> String.format(
                java.util.Locale.UK,
                "Round-trip trade: ran +%.2f pts in favour before closing red. Breakeven at +1R would have protected it.",
                mfe,
            )
            else -> String.format(
                java.util.Locale.UK,
                "Peak gain +%.2f pts vs %.2f pts drawdown heat (%.0f%% captured).",
                mfe, mae, capture,
            )
        }

        return Summary(
            maePts = mae,
            mfePts = mfe,
            exitCapturePct = capture,
            leftOnTablePts = leftOnTable,
            avoidedReversalPts = avoidedReversal,
            possibleStopHunt = stopHunt,
            stopHuntReversalPts = postBestFromEntry,
            lesson = lesson,
            missedSetups = topMissed,
        )
    }
}
