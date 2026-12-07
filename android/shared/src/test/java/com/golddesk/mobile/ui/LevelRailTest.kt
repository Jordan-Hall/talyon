package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LevelRailTest {
    @Test fun labelsSitAtTheirPricesAndNeverOverlap() {
        // The owner's gold sell: entry, stop, now, target, highest first.
        val y = Rail.labelPositions(listOf(3891.27, 3871.92, 3869.02, 3863.25), 150f, 30f)
        assertEquals(0f, y[0], 0.01f)
        assertEquals(150f, y[3], 0.01f)
        val sorted = y.sorted()
        for (i in 1 until sorted.size) assertTrue("gap $sorted", sorted[i] - sorted[i - 1] >= 29.99f)
        assertTrue(y.all { it in 0f..150f })
    }

    @Test fun aCrowdTooTallIsSpreadEvenly() {
        val y = Rail.labelPositions(List(8) { 100.0 + it * 0.01 }, 100f, 30f)
        assertTrue(y.all { it in 0f..100f })
        assertEquals(8, y.toSet().size)
    }

    @Test fun aStrategyTradeSaysWhichStrategyNeverItsTag() {
        assertEquals("From Gold breakout H1 strategy", originWords("st:gold_breakout_h1#7be32ad1", pending = false))
        val names = mapOf("s1f0c9a7be32" to "London gold breakout", "lib_order_block_vwap_flow" to "Order block with VWAP")
        assertEquals("From your strategy: London gold breakout", originWords("st:s1f0c9a7be32#7be32ad1", pending = false, names = names))
        assertEquals("Order block with VWAP", strategyName("st:lib_order_block_vwa#7be32ad1", names))
        assertEquals(null, strategyName("st:lib#7be32ad1", names))
        assertEquals(null, strategyName("mobile#7be32ad1", names))
        assertTrue(originWords("mobile", pending = false).startsWith("Your trade"))
        assertTrue(originWords("", pending = true).startsWith("Your order"))
    }
}

class DayTotalsTest {
    @Test fun aTradeCountsOnTheBrokerDayItClosed() {
        fun t(close: Long, net: Double) = Trade(1, "XAUUSD", "buy", close - 60, close, 1.0, 1.0, 0.01, net, 0.0, 0.0, emptyList())
        // 22:30 UTC on day 10 is already day 11 on a broker clock three hours ahead.
        val late = 10 * 86_400L + 22 * 3600 + 1800
        val totals = dayTotals(listOf(t(late, 5.0), t(10 * 86_400L + 3600, -2.0), t(10 * 86_400L + 7200, 1.0)), 3 * 3600)
        assertEquals(5.0, totals[11]!!, 1e-9)
        assertEquals(-1.0, totals[10]!!, 1e-9)
    }

    @Test fun theMonthSplitsBySourceAndNamesItsBestAndWorstDay() {
        fun t(day: Long, net: Double, from: String) = Trade(1, "XAUUSD", "buy", day * 86_400L, day * 86_400L + 60, 1.0, 1.0, 0.01, net, 0.0, 0.0, emptyList(), openComment = from)
        val trades = listOf(t(3, 40.0, "AUTO a"), t(4, -53.0, "Chan"), t(5, 56.1, "AUTO a"), t(5, 41.2, "DeskAlpha"))
        val rows = sourceTotals(trades) { if (it.openComment.startsWith("AUTO")) "Strategies" else it.openComment }
        assertEquals(listOf("Strategies", "DeskAlpha", "Chan"), rows.map { it.first })
        assertEquals(96.1, rows[0].second, 1e-9)
        val (best, worst) = bestAndWorst(dayTotals(trades, 0))!!
        assertEquals(5L to 97.3, best.first to Math.round(best.second * 10) / 10.0)
        assertEquals(4L, worst.first)
        assertEquals(null, bestAndWorst(dayTotals(trades.take(1), 0)))
        assertEquals("Mon 5", journalDay(4))
    }
}
