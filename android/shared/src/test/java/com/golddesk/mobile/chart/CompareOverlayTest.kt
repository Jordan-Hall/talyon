package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CompareOverlayTest {
    private fun bar(t: Long, c: Double) = CoreBar(t, c, c, c, c, 1.0)
    private fun series(vararg bars: CoreBar) = BarSeries(1).apply { replaceAll(bars.toList()) }

    @Test fun bothStartLevelAtTheLeftEdge() {
        val line = CompareOverlay("B", listOf(bar(1, 10.0), bar(2, 20.0), bar(3, 22.0)))
            .line(series(bar(1, 90.0), bar(2, 100.0), bar(3, 101.0)), 1, 2)!!
        assertEquals(100.0, line.values[0], 1e-9)
        assertEquals(110.0, line.values[1], 1e-9)
        assertEquals(10.0, line.percent, 1e-9)
    }

    @Test fun aClosedMarketHoldsItsLastPriceAndALaterOneIsNeverRead() {
        val line = CompareOverlay("B", listOf(bar(1, 50.0), bar(4, 75.0)))
            .line(series(bar(1, 100.0), bar(2, 100.0), bar(3, 100.0)), 0, 2)!!
        assertEquals(listOf(100.0, 100.0, 100.0), line.values.toList())
    }

    @Test fun nothingIsDrawnBeforeTheOtherMarketHasAPrice() {
        val s = series(bar(1, 100.0), bar(5, 100.0))
        val line = CompareOverlay("B", listOf(bar(4, 50.0))).line(s, 0, 1)!!
        assertTrue(line.values[0].isNaN())
        assertEquals(100.0, line.values[1], 1e-9)
        assertNull(CompareOverlay("B", emptyList()).line(s, 0, 1))
        assertNull(CompareOverlay("B", listOf(bar(1, 5.0))).line(s, 0, 2))
    }
}
