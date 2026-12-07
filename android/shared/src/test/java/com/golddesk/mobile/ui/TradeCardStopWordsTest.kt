package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class TradeCardStopWordsTest {
    @Test
    fun aStopPastTheEntryLocksProfitAndOneShortOfItRisksLoss() {
        // the owner's gold sell: entry 3891.27, stop 3871.92 is 193.5 pips in profit
        assertEquals("locks +193.5 pips\n+14.61", stopWords(193.5, 14.61))
        assertEquals("risks 20.0 pips\n−1.50", stopWords(-20.0, -1.5))
        assertEquals("at entry: no loss", stopWords(0.0, 0.0))
        assertEquals("locks +5.0 pips", stopWords(5.0, null))
    }
}
