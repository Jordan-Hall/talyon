package com.golddesk.mobile

import com.golddesk.mobile.data.ManagedTrade
import com.golddesk.mobile.data.SignalBasket
import com.golddesk.mobile.ui.tradeGroups
import org.junit.Assert.*
import org.junit.Test

class TradeGroupsTest {
    private fun trade(id: Long, comment: String = "", symbol: String = "XAUUSD", pending: Boolean = false) =
        ManagedTrade(id, symbol, "buy", .01, 2000.0, 1990.0, 2020.0, pending, comment = comment)

    @Test fun rootOpenAndPendingLayersShareOneGroupWithoutMergingUnrelatedTrades() {
        val grouped = tradeGroups(listOf(trade(10), trade(12, "layer:10:2#receipt", pending = true), trade(11, "layer:10:1"), trade(20)), emptyList())
        assertEquals(2, grouped.size)
        assertEquals(listOf(10L, 11L, 12L), grouped.first().trades.map { it.ticket })
        assertEquals(20L, grouped.last().trades.single().ticket)
    }
    @Test fun basketIdentityKeepsSeparateCallsFromSameChannelApart() {
        val baskets = listOf(SignalBasket(id = "a", channel = "Channel", symbol = "XAUUSD", tickets = listOf(1, 2)),
            SignalBasket(id = "b", channel = "Channel", symbol = "XAUUSD", tickets = listOf(3, 4)))
        val grouped = tradeGroups((1L..4L).map { trade(it) }, baskets)
        assertEquals(listOf(2, 2), grouped.map { it.trades.size })
        assertNotEquals(grouped[0].id, grouped[1].id)
    }
    @Test fun malformedAndCrossSymbolTagsCannotMergeUnrelatedPositions() {
        val grouped = tradeGroups(listOf(trade(10), trade(11, "layer:10:oops"), trade(12, "layer:10:2", symbol = "BTCUSD")), emptyList())
        assertEquals(3, grouped.size)
    }
    @Test fun ambiguousBasketMembershipRemainsAnIndividualTrade() {
        val baskets = listOf(SignalBasket(id = "a", symbol = "XAUUSD", tickets = listOf(1)), SignalBasket(id = "b", symbol = "XAUUSD", tickets = listOf(1, 2)))
        assertEquals(2, tradeGroups(listOf(trade(1), trade(2)), baskets).size)
    }
}
