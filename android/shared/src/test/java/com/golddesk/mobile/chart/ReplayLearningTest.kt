package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReplayLearningTest {

    @Test
    fun detectsStopHuntAndMissedSetup() {
        val base = 1_700_000_000L
        val bars = ArrayList<CoreBar>()
        for (i in 0 until 20) {
            bars += CoreBar(base + i * 300L, 100.0, 101.0, 99.0, 100.0, 10.0)
        }
        bars += CoreBar(base + 20 * 300L, 100.0, 100.5, 99.0, 99.2, 12.0)
        bars += CoreBar(base + 21 * 300L, 99.2, 99.5, 97.2, 97.5, 20.0)
        for (i in 22 until 35) {
            val px = 98.0 + (i - 21) * 1.4
            bars += CoreBar(base + i * 300L, px - 0.5, px + 1.0, px - 0.8, px, 15.0)
        }
        val review = TradeReview(
            symbol = "XAUUSD",
            isBuy = true,
            openTime = bars[20].time,
            closeTime = bars[21].time,
            entry = 100.0,
            exit = 97.5,
            stop = 97.5,
            targets = listOf(106.0),
            marks = emptyList(),
            net = -50.0,
        )
        val events = listOf(
            MarketStructureEvent(kind = "bos", direction = "bullish", index = 22, time = bars[22].time, knownAt = 24, knownTime = bars[24].time, price = 102.0, bottom = 100.0),
        )
        val sum = ReplayLearning.analyze(bars, review, 20, 21, events)
        assertNotNull(sum)
        assertTrue(sum!!.possibleStopHunt)
        assertTrue(sum.leftOnTablePts > 10.0)
        assertEquals(1, sum.missedSetups.size)
        assertEquals(24, sum.missedSetups[0].index)
    }
}
