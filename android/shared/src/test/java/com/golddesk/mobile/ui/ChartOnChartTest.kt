package com.golddesk.mobile.ui

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartOnChartTest {
    private fun row(key: String, problem: String? = null) = OnChart(key, key, false, null, {}, problem = problem)

    @Test fun `the list says how many there are and how many failed`() {
        assertEquals("Nothing added", OnChartWords.title(emptyList()))
        assertEquals("2 on the chart", OnChartWords.title(listOf(row("a"), row("b"))))
        assertEquals("2 on the chart, ▲ 1 not drawn", OnChartWords.title(listOf(row("a"), row("b", "no prices"))))
    }

    @Test fun `the quick panel stays whole and never covers the price that was pressed`() {
        val w = 236; val h = 300
        for (maxW in listOf(320, 411, 900)) for (x in 0..maxW step 20) for (y in 0..700 step 50) {
            val (px, py) = beside(Offset(x.toFloat(), y.toFloat()), w, h, maxW, 700, 18)
            assertTrue(px >= 0 && py >= 0 && px + w <= maxW && py + h <= 700)
            assertTrue("$maxW $x $y", x !in px..px + w || y !in py..py + h)
        }
    }
}
