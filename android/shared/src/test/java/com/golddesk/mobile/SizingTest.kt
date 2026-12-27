package com.golddesk.mobile

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.Sizing
import org.junit.Assert.assertEquals
import org.junit.Test

class SizingTest {
    private val xau = CoreSpec(symbol = "XAUUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 1.0, volumeMin = 0.01, volumeStep = 0.01, volumeMax = 100.0)

    @Test
    fun lotsForRiskUsesPipValue() {
        // 1 lot = 10/pip on XAUUSD; 1% of 10,000 = 100 over 20 pips → 0.5 lots
        assertEquals(0.5, Sizing.lotsForRisk(10_000.0, 1.0, 20.0, xau), 1e-9)
        // rounds down to the step
        assertEquals(0.33, Sizing.lotsForRisk(10_000.0, 1.0, 30.0, xau), 1e-9)
        // unaffordable → 0, never the minimum lot
        assertEquals(0.0, Sizing.lotsForRisk(10.0, 0.1, 200.0, xau), 0.0)
        assertEquals(0.0, Sizing.lotsForRisk(0.0, 1.0, 20.0, xau), 0.0)
        // clamps to max
        assertEquals(0.0, Sizing.lotsForRisk(1e9, 5.0, 1.0, xau), 0.0)
        assertEquals("The most you can enter is 100 lots", Sizing.cashProblem(5e7, 1.0, xau, "USD")!!.substringAfter(". "))
    }

    @Test
    fun riskCashAndStops() {
        assertEquals(100.0, Sizing.riskCash(xau, 0.5, 2000.0, 1998.0), 1e-9)
        assertEquals(20.0, Sizing.pipsBetween(xau, 2000.0, 1998.0), 1e-9)
        assertEquals(1998.0, Sizing.stopFromPips(xau, 2000.0, 20.0, buy = true, isStopLoss = true), 1e-9)
        assertEquals(2004.0, Sizing.stopFromPips(xau, 2000.0, 40.0, buy = true, isStopLoss = false), 1e-9)
        assertEquals(2002.0, Sizing.stopFromPips(xau, 2000.0, 20.0, buy = false, isStopLoss = true), 1e-9)
        assertEquals(1996.0, Sizing.stopFromPips(xau, 2000.0, 40.0, buy = false, isStopLoss = false), 1e-9)
        assertEquals(0.0, Sizing.stopFromPips(xau, 2000.0, 0.0, buy = true, isStopLoss = true), 0.0)
        assertEquals(2000.13, Sizing.roundPrice(xau, 2000.125), 1e-9)
    }
}
