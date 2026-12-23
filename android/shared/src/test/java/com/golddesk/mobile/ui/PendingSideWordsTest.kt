package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class PendingSideWordsTest {
    @Test fun aLimitWaitsForABetterPriceAndAStopForAWorseOne() {
        assertEquals("A buy limit goes below the price now.", pendingSideWords("buy_limit"))
        assertEquals("A sell limit goes above the price now.", pendingSideWords("sell_limit"))
        assertEquals("A buy stop goes above the price now.", pendingSideWords("buy_stop"))
        assertEquals("A sell stop limit goes below the price now.", pendingSideWords("sell_stop_limit"))
    }
}
