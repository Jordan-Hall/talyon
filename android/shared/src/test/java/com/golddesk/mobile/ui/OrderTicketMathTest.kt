package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreSpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OrderTicketMathTest {

    private val goldSpec = CoreSpec(
        symbol = "XAUUSD",
        digits = 2,
        point = 0.01,
        tickSize = 0.01,
        tickValue = 1.0,
        volumeMin = 0.01,
        volumeStep = 0.01,
        volumeMax = 50.0,
        contractSize = 100.0,
        marginPerLot = 2500.0,
    )

    @Test
    fun riskPercentAutoSizesExactLotsAndSplitLegs() {
        val plan = OrderTicketMath.calculate(
            isBuy = true,
            orderKind = "market",
            bid = 2599.80,
            ask = 2600.00,
            customEntry = null,
            stopPrice = 2595.00,
            targetPrice = 2615.00,
            sizingMode = OrderTicketMath.SizingMode.RISK_PCT,
            riskPctInput = 1.0,
            riskCashInput = 0.0,
            fixedLotsInput = 0.01,
            equity = 10_000.0,
            freeMargin = 8_000.0,
            spec = goldSpec,
            splitTarget = true,
        )
        assertNull(plan.error)
        assertTrue(plan.validStop)
        assertTrue(plan.validTarget)
        assertEquals(0.20, plan.lots, 1e-6)
        assertEquals(100.0, plan.riskCash, 1e-6)
        assertEquals(300.0, plan.rewardCash, 1e-6)
        assertEquals(3.0, plan.rrRatio ?: 0.0, 1e-6)
        assertEquals(500.0, plan.estimatedMargin, 1e-6)
        assertEquals(2, plan.legs.size)
        assertEquals(0.10, plan.legs[0].lots, 1e-6)
        assertEquals(2607.50, plan.legs[0].price, 1e-6)
    }

    @Test
    fun stopByPipsAndWrongSideValidationWork() {
        val stop = OrderTicketMath.stopByPips(true, 2600.0, 50.0, goldSpec)
        assertEquals(2595.0, stop ?: 0.0, 1e-6)

        val bad = OrderTicketMath.calculate(
            isBuy = true,
            orderKind = "market",
            bid = 2599.80,
            ask = 2600.00,
            customEntry = null,
            stopPrice = 2605.00,
            targetPrice = null,
            sizingMode = OrderTicketMath.SizingMode.FIXED_LOTS,
            riskPctInput = 1.0,
            riskCashInput = 0.0,
            fixedLotsInput = 0.10,
            equity = 10_000.0,
            freeMargin = 8_000.0,
            spec = goldSpec,
        )
        assertNotNull(bad.error)
        assertTrue(bad.error!!.contains("below entry"))
    }

    private fun plan(
        spec: CoreSpec = goldSpec,
        stop: Double? = 2595.0,
        mode: OrderTicketMath.SizingMode = OrderTicketMath.SizingMode.RISK_PCT,
        lots: Double = 0.01,
        split: Boolean = false,
        rule: String? = null,
        target: Double? = 2615.0,
    ) = OrderTicketMath.calculate(
        isBuy = true, orderKind = "market", bid = 2599.80, ask = 2600.00, customEntry = null,
        stopPrice = stop, targetPrice = target, sizingMode = mode, riskPctInput = 1.0, riskCashInput = 0.0,
        fixedLotsInput = lots, equity = 10_000.0, freeMargin = 8_000.0, spec = spec, splitTarget = split, stopRule = rule,
    )

    @Test
    fun aMarketWithoutBrokerDetailsIsNeverRiskSizedAsGold() {
        val unknown = CoreSpec(symbol = "EURUSD", tickValue = 0.0)
        val p = plan(spec = unknown)
        assertNotNull(p.error)
        assertTrue(p.error!!.contains("details"))
        assertEquals(0.0, p.riskCash, 1e-9)
        // Fixed lots still work; the risk shows as not known rather than a guess.
        assertNull(plan(spec = unknown, mode = OrderTicketMath.SizingMode.FIXED_LOTS, lots = 0.10).error)
    }

    @Test
    fun aStopIsAskedForOnlyByTheTradersRuleOrBySizingOnRisk() {
        val lots = OrderTicketMath.SizingMode.FIXED_LOTS
        val free = plan(stop = null, target = null, mode = lots, lots = 0.10)
        assertNull(free.error)
        assertEquals(0.0, free.stopPrice, 0.0)
        assertEquals(0.0, free.targetPrice, 0.0)
        assertEquals(0.10, free.lots, 1e-9)
        val ruled = plan(stop = null, mode = lots, lots = 0.10, rule = "Every trade carries a stop")
        assertTrue(ruled.error!!.contains("Every trade carries a stop"))
        assertNull(plan(mode = lots, lots = 0.10, rule = "Every trade carries a stop").error)
        assertTrue(plan(stop = null).error!!.contains("size by risk"))
        // A stop typed wrongly stops the order. It is not "no stop".
        assertTrue(plan(stop = Double.NaN, mode = lots, lots = 0.10).error!!.contains("stop is not a price"))
        assertTrue(plan(target = Double.NaN, mode = lots, lots = 0.10).error!!.contains("target is not a price"))
    }

    @Test
    fun splitLegsAlwaysAddUpToTheLotsShown() {
        val tiny = plan(mode = OrderTicketMath.SizingMode.FIXED_LOTS, lots = 0.01, split = true)
        assertTrue(tiny.legs.isEmpty())
        assertNotNull(tiny.error)
        val odd = plan(mode = OrderTicketMath.SizingMode.FIXED_LOTS, lots = 0.03, split = true)
        assertNull(odd.error)
        assertEquals(0.03, odd.legs.sumOf { it.lots }, 1e-9)
    }
}
