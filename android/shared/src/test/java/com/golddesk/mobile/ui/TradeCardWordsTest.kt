package com.golddesk.mobile.ui

import java.util.TimeZone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TradeCardWordsTest {
    private val utc = TimeZone.getTimeZone("UTC")

    @Test
    fun anOldPriceSaysWhenItArrived() {
        val sunday = 1_798_356_240_000L // Sun 27 Dec 2026 07:24 UTC
        val close = 1_798_149_540_000L // Thu 24 Dec 2026 21:59 UTC
        assertEquals("Last price Thu 21:59", TradeCardWords.lastPrice(close, sunday, utc))
        assertEquals("Last price 07:14", TradeCardWords.lastPrice(sunday - 600_000, sunday, utc))
        assertEquals("Last price 17 Dec 07:24", TradeCardWords.lastPrice(sunday - 10 * 86_400_000L, sunday, utc))
        assertEquals("No price yet", TradeCardWords.lastPrice(0, sunday, utc))
    }

    @Test
    fun eachEndingGivesTheWholeTotalAndHowFarOffItIs() {
        // stop 2.63 down on price with 0.21 swap paid: 2.42 down in all
        assertEquals(Ending("If the stop hits", "−$2.42 loss", false, "161.515 · 34.8 pips away"),
            TradeCardWords.ending("If the stop hits", -2.63 + 0.21, "USD", "161.515", -34.8, "pips"))
        assertEquals(Ending("If the target hits", "+$16.88 profit", true, "164.638 · 277.5 pips away"),
            TradeCardWords.ending("If the target hits", 16.88, "USD", "164.638", 277.5, "pips"))
        assertEquals("No gain or loss", TradeCardWords.ending("If the stop hits", 0.0, "USD", "161.940", 1.0, "pips").money)
        // a stop moved past the entry keeps a profit, and says so
        assertEquals("+$1.00 profit", TradeCardWords.ending("If the stop hits", 1.0, "USD", "162.0", -5.0, "pips").money)
        assertEquals("—", TradeCardWords.ending("If the stop hits", null, "USD", "162.0", null, "pips").money)
    }

    @Test
    fun theSwapIsShownApartFromThePrice() {
        // the owner's USDJPY buy over Christmas: 0.48 down on price, 0.21 paid in swap
        assertEquals("Price −0.48 · swap +0.21", TradeCardWords.split(-0.2657, 0.21))
        assertNull(TradeCardWords.split(-0.4757, 0.0))
    }
}
