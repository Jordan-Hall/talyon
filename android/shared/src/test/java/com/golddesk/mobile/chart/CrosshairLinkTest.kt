package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CrosshairLinkTest {
    // Four M15 bars from 10:00, then a gap (market shut), then one at 12:00.
    private val times = longArrayOf(36_000, 36_900, 37_800, 38_700, 43_200)

    @Test
    fun aMomentFindsTheBarThatContainsIt() {
        assertEquals(0, CrosshairLink.barIndexAt(times, times.size, 900, 36_000))
        assertEquals(1, CrosshairLink.barIndexAt(times, times.size, 900, 37_000))
        assertEquals(4, CrosshairLink.barIndexAt(times, times.size, 900, 43_500))
    }

    @Test
    fun aHigherTimeframePaneMarksTheBarThatSpansTheMoment() {
        val h1 = longArrayOf(36_000, 39_600)
        assertEquals(0, CrosshairLink.barIndexAt(h1, h1.size, 3_600, 38_700))
    }

    @Test
    fun noBarWhenTheMarketWasShutOrBeforeTheSeries() {
        assertNull(CrosshairLink.barIndexAt(times, times.size, 900, 40_000))
        assertNull(CrosshairLink.barIndexAt(times, times.size, 900, 10))
        assertNull(CrosshairLink.barIndexAt(times, times.size, 900, 44_200))
        assertNull(CrosshairLink.barIndexAt(LongArray(0), 0, 900, 36_000))
    }
}
