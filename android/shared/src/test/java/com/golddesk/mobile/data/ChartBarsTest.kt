package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Test

class ChartBarsTest {
    private fun bar(t: Long, close: Double) = CoreBar(t, close, close, close, close, 0.0)

    @Test
    fun theDesksHistoryAndThePhonesNewestBarsMakeOneSeries() {
        val hub = listOf(bar(100, 1.0), bar(200, 2.0), bar(300, 3.0))
        val phone = listOf(bar(300, 3.5), bar(400, 4.0))
        val merged = ChartBars.merge(hub, phone)
        assertEquals(listOf(100L, 200L, 300L, 400L), merged.map { it.time })
        assertEquals(3.5, merged[2].close, 0.0)
    }

    @Test
    fun mergePreservesHubOpenAndRangeWhenPhoneJoinedMidCandle() {
        val hub = listOf(CoreBar(300, open = 3642.5, high = 3643.0, low = 3638.8, close = 3639.5, volume = 50.0))
        val phonePartial = listOf(CoreBar(300, open = 3638.8, high = 3640.3, low = 3638.8, close = 3640.29, volume = 5.0))
        val merged = ChartBars.merge(hub, phonePartial).single()
        assertEquals(3642.5, merged.open, 0.0)
        assertEquals(3643.0, merged.high, 0.0)
        assertEquals(3638.8, merged.low, 0.0)
        assertEquals(3640.29, merged.close, 0.0)
    }
}
