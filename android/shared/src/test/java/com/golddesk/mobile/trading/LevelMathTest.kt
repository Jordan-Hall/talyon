package com.golddesk.mobile.trading

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LevelMathTest {
    // BTC: tick 0.01 worth 0.01 per lot, pip 1.0. A 2.02-lot buy at 85862.12.
    private val buy = LevelMath(buy = true, entry = 85862.12, volume = 2.02, tickSize = 0.01, tickValue = 0.01, pipSize = 1.0)
    private val sell = buy.copy(buy = false)

    @Test fun buyStopBelowEntryIsANegativeMoveAndALoss() {
        assertEquals(-355.68, buy.pips(85506.44), 1e-6)
        assertEquals(718.47, buy.lossAtStop(85506.44), 0.01)
        assertTrue(buy.stopOnLossSide(85506.44))
    }

    @Test fun targetIsMeasuredInTimesTheRisk() {
        val r = buy.r(86832.67, stop = 85506.44)!!
        assertEquals(970.55 / 355.68, r, 1e-6)
        assertEquals("2.7R", LevelMath.rWords(r))
    }

    @Test fun sellMirrorsTheSigns() {
        assertEquals(355.68, sell.pips(85506.44), 1e-6)
        assertEquals(0.0, sell.lossAtStop(85506.44), 1e-9) // a sell stop below entry locks profit
        assertTrue(sell.money(85506.44) > 0)
        assertNull(sell.r(85000.0, stop = 85506.44))
    }

    @Test fun snapsToTheTickWithoutBinaryNoise() {
        val gold = LevelMath(true, 2000.0, 0.01, 0.01, 1.0, 0.1)
        assertEquals(2000.3, gold.snap(2000.1 + 0.2), 0.0)
        assertEquals(1999.5, gold.priceAtPips(-5.0), 0.0)
    }

    @Test fun wordsUseATrueMinus() {
        assertEquals("−356 pips", LevelMath.pipsWords(-355.68))
        assertEquals("+9.5 pips", LevelMath.pipsWords(9.5))
        assertEquals("—", LevelMath.rWords(null))
    }
}
