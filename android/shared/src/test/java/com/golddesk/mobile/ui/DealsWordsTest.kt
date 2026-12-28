package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreDeal
import org.junit.Assert.assertEquals
import org.junit.Test

class DealsWordsTest {
    private fun deal(ticket: Long, entry: String, volume: Double, profit: Double) =
        CoreDeal(ticket = ticket, positionId = 1, symbol = "XAUUSD", side = if (entry == "in") "buy" else "sell", entry = entry, volume = volume, price = 2000.0, profit = profit, time = ticket)

    /** A trade closed in two parts is one row with its whole size and money, and is not called layered. */
    @Test fun aTradeClosedInPartsIsOneTrade() {
        val t = aggregateTrades(listOf(deal(1, "in", 0.02, 0.0), deal(2, "out", 0.01, -1.0), deal(3, "out", 0.01, -1.46))).single()
        assertEquals(0.02, t.volume, 1e-9)
        assertEquals(-2.46, t.net, 1e-9)
        assertEquals("3: opened once, closed in 2 parts", dealsWords(t))
        assertEquals("3: opened 2 times, closed once", dealsWords(aggregateTrades(listOf(deal(1, "in", 0.01, 0.0), deal(2, "in", 0.01, 0.0), deal(3, "out", 0.02, 5.0))).single()))
    }
}
