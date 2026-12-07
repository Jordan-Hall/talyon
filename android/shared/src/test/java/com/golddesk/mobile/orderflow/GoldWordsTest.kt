package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GoldWordsTest {
    private val gold = OfMeta("GCZ6", "COMEX gold futures order flow", 1, 0, 1, 1000, 60_000, listOf(OfVenue(0, "COMEX")))
    private val btc = OfMeta("BTCUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, emptyList())

    @Test fun goldChartsAreRecognisedWhateverTheBrokerCallsThem() {
        for (s in listOf("XAUUSD", "XAUUSD.r", "xauusdm", "GOLD", "GOLD.i")) assertTrue(s, OrderFlowSymbols.isGold(s))
        for (s in listOf("BTCUSD", "XAGUSD", "EURUSD")) assertFalse(s, OrderFlowSymbols.isGold(s))
        assertNull(OrderFlowSymbols.forChart("XAUUSD")) // gold never asks the hub's public feeds
    }

    @Test fun theBasisLabel() {
        assertEquals("COMEX gold futures order flow, aligned to spot by −$12.40", OrderFlowAlign.goldLabel(-12.4))
        assertEquals("Aligned to your chart: +$3.00", OrderFlowAlign.label(3.0))
    }

    @Test fun aLadderClickBecomesASpotPrice() {
        // Futures 2662.5 with spot 12.40 below: the order goes at 2650.10 on the broker's two digits.
        assertEquals(2650.10, OrderFlowAlign.brokerPrice(26625, 1, -12.4, 2), 1e-9)
        assertEquals("2,662.5", OrderFlowWords.price(26625, 1, OrderFlowWords.priceDigits(1, 1)))
    }

    @Test fun sizesInTheStreamsOwnUnits() {
        assertEquals("contracts", OrderFlowWords.unit(gold))
        assertEquals("BTC", OrderFlowWords.unit(btc))
        assertEquals("25", OrderFlowWords.amount(25.0, gold))
        assertEquals("1,250", OrderFlowWords.amount(1250.0, gold))
        assertEquals("▲ +3", OrderFlowWords.delta(3.0, gold))
        assertEquals("▼ −40", OrderFlowWords.delta(-40.0, gold))
        assertEquals("0", OrderFlowWords.delta(0.0, gold))
        assertEquals(OrderFlowWords.delta(1.25), OrderFlowWords.delta(1.25, btc))
        assertEquals(25L, OrderFlowWords.lots(OrderFlowPrefs.GOLD.largeLotCoins, gold.lot, gold.qd))
        assertEquals("COMEX", OrderFlowWords.venueLabel(gold, 0))
    }
}
