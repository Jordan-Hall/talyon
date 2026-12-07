package com.golddesk.mobile.chart

import org.junit.Assert.*
import org.junit.Test

class SplitLayoutTest {
    private val gold = ChartPane("XAUUSD", "M15")
    private val choices = listOf("XAUUSD", "BTCUSD", "USDX")

    @Test fun growingOpensMarketsNotYetShownAtTheTradingTimeframe() {
        val three = SplitLayout(listOf(gold)).withCount(3, choices)
        assertEquals(listOf(gold, ChartPane("BTCUSD", "M15"), ChartPane("USDX", "M15")), three.panes)
        assertEquals(0, three.focus)
        assertEquals(listOf(1f, 1f, 1f), three.weights)
    }

    @Test fun shrinkingKeepsTheTradingPane() {
        val three = SplitLayout(listOf(gold)).withCount(3, choices).focusOn(2)
        val one = three.withCount(1, choices)
        assertEquals(listOf(ChartPane("USDX", "M15")), one.panes)
        assertEquals(0, one.focus)
        val two = three.withCount(2, choices)
        assertEquals(listOf("XAUUSD", "USDX"), two.panes.map { it.symbol })
        assertEquals(1, two.focus)
    }

    @Test fun aDividerMovesItsTwoNeighboursButNeverHidesOne() {
        val two = SplitLayout(listOf(gold)).withCount(2, choices)
        val moved = two.resized(0, 0.25f)
        assertEquals(1.5f, moved.weights[0], 1e-6f)
        assertEquals(0.5f, moved.weights[1], 1e-6f)
        val squeezed = two.resized(0, 5f)
        assertEquals(2 * SplitLayout.MIN_SHARE, squeezed.weights[1], 1e-6f)
        assertEquals(2f, squeezed.weights.sum(), 1e-6f)
        assertSame(two, two.resized(1, 0.1f))
        assertEquals(listOf(1f, 1f), moved.equalHeights().weights)
    }

    @Test fun savedLayoutsRoundTripAndBadOnesFallBack() {
        val layout = SplitLayout(listOf(gold)).withCount(3, choices).focusOn(1).resized(1, -0.1f)
        assertEquals(layout, SplitLayout.parse(layout.encode(), gold))
        for (bad in listOf("", "junk", "5|1|XAUUSD:M15", "0|NaN|XAUUSD:M15", "0|1,1|XAUUSD:M15", "0|1|:M15")) {
            assertEquals(SplitLayout(listOf(gold)), SplitLayout.parse(bad, gold))
        }
    }

    @Test fun panesOutsideABrandsMarketsMoveToOnesItShows() {
        val layout = SplitLayout(listOf(gold, ChartPane("EURUSD", "H1"), ChartPane("US500", "M5")), focus = 0)
        val limited = layout.limitedTo(choices)
        assertEquals(listOf(gold, ChartPane("BTCUSD", "H1"), ChartPane("USDX", "M5")), limited.panes)
        val focusedElsewhere = SplitLayout(listOf(ChartPane("EURUSD", "M5"), gold), focus = 0).limitedTo(choices)
        assertEquals("EURUSD", focusedElsewhere.panes[0].symbol)
        assertSame(layout, layout.limitedTo(emptyList()))
    }
}
