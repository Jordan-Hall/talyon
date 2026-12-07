package com.golddesk.mobile.trading

import org.junit.Assert.*
import org.junit.Test

class TradeMathTest {
    private val limits = TradeMath.Limits(0.01, 0.01, 0.01, 100.0)
    @Test fun minimumLotCannotBecomeAnUnrequestedFullClose() {
        assertNull(TradeMath.fraction(0.01, 50, limits))
        assertTrue(runCatching { TradeMath.split(0.01, 0.01, limits) }.isFailure)
    }
    @Test fun percentagesFloorToExecutableLots() {
        assertEquals(0.01, TradeMath.fraction(0.03, 50, limits)!!.close, 1e-9)
        assertEquals(0.003, TradeMath.fraction(0.007, 50, limits.copy(minimum = 0.001, step = 0.001))!!.close, 1e-9)
    }
    @Test fun blankOrInvalidProtectionNeverBecomesZero() {
        for (v in listOf("", "broken", "NaN", "1e5", "2,000.25")) assertTrue(runCatching { TradeMath.price(v, 0.01, false) }.isFailure)
        assertEquals(0.0, TradeMath.price("", 0.01, true), 0.0)
    }
    @Test fun breakevenNeverLoosensAnAlreadyProtectedStop() {
        assertFalse(TradeMath.breakeven(true, 2000.0, 2001.0, 2005.0, 2005.2, limits).available)
        assertFalse(TradeMath.breakeven(false, 2000.0, 1999.0, 1994.8, 1995.0, limits).available)
    }
    @Test fun sellUsesExecutableAsk() {
        assertFalse(TradeMath.breakeven(false, 2000.0, 2010.0, 1999.0, 2000.2, limits).available)
    }
    @Test fun formattingPreservesFractionalLots() { assertEquals("0.003", TradeMath.format(0.003)) }
    @Test fun brokerTickAndRemainderAreValidated() {
        assertTrue(runCatching { TradeMath.price("2000.1", 0.25, false) }.isFailure)
        assertTrue(runCatching { TradeMath.split(0.035, 0.01, limits) }.isFailure)
    }
    @Test fun staleAndFutureQuotesAreUnavailable() {
        assertFalse(TradeMath.fresh(100000, 10000, 60000)); assertFalse(TradeMath.fresh(100000, 110000, 60000))
    }
}
