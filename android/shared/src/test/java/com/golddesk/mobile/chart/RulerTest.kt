package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Test

class RulerTest {
    @Test
    fun `a point is the last digit of the quote, not a pip`() {
        // BTCUSD: two digits, so 4978.69 is 497869 points — the number MT5
        // shows. In pips (pip = 1.0 there) the same move is 4979.
        val m = measurement(71960.76, 76939.45, 4, 86_400, 2)
        assertEquals(497869L, m.points)
        assertEquals(6.92, m.pct, 0.01)
    }

    @Test
    fun `gold measures in its own points`() {
        // XAUUSD: two digits as well, so a 12.30 move is 1230 points.
        assertEquals(1230L, measurement(4280.00, 4292.30, 6, 900, 2).points)
        // A five-digit pair: 0.00120 is 120 points.
        assertEquals(120L, measurement(1.08000, 1.08120, 3, 3600, 5).points)
    }

    @Test
    fun `a downward measurement is signed`() {
        val m = measurement(4292.30, 4280.00, 6, 900, 2)
        assertEquals(-1230L, m.points)
        assertEquals("-1230 points (-0.29%, -12.30)", m.lines(2)[0])
    }

    @Test
    fun `the span reads in the largest unit that says something`() {
        assertEquals("45m", spanText(2_700))
        assertEquals("3h", spanText(10_800))
        assertEquals("3h 15m", spanText(11_700))
        assertEquals("4d", spanText(345_600))
        assertEquals("4d 6h", spanText(367_200))
    }

    @Test
    fun `the box says how far and how long`() {
        val m = measurement(71960.76, 76939.45, 4, 86_400, 2)
        assertEquals("4 bars, 4d", m.lines(2)[1])
    }
}
