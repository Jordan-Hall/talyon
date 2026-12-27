package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.OrderSize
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

    @Test
    fun aSizeOutsideTheMarketsRangeIsRefusedAndNeverMovedIntoIt() {
        val typed = OrderTicketMath.SizingMode.FIXED_LOTS
        fun box(text: String) = plan(mode = typed, lots = OrderSize.typed(text))
        fun refused(text: String, why: String) = box(text).let { assertEquals(why, it.error); assertEquals(0.0, it.lots, 0.0) }
        refused("59990.29", "The most you can enter is 50 lots")
        refused("50.01", "The most you can enter is 50 lots")
        refused("0.001", "The least you can enter is 0.01 lots")
        refused("0.015", "The size must go up in steps of 0.01 lots")
        refused("", "Enter a size in lots")
        refused("abc", "The size isn’t a number")
        for ((text, lots) in listOf("0,1" to 0.1, "0.01" to 0.01, "0.10" to 0.1)) { assertNull(text, box(text).error); assertEquals(lots, box(text).lots, 0.0) }
        // The largest size there is, on an account that can carry it.
        val most = OrderTicketMath.calculate(true, "market", 2599.80, 2600.0, null, 2595.0, 2615.0, typed, 1.0, 0.0, 50.0, 1e6, 1e6, goldSpec)
        assertNull(most.error); assertEquals(50.0, most.lots, 0.0)
    }

    @Test
    fun aRiskThatWorksOutOutsideTheRangeIsRefused() {
        val cash = OrderTicketMath.SizingMode.RISK_CASH
        val pct = OrderTicketMath.SizingMode.RISK_PCT
        fun at(mode: OrderTicketMath.SizingMode, percent: Double, money: Double, equity: Double) =
            OrderTicketMath.calculate(true, "market", 2599.80, 2600.0, null, 2595.0, 2615.0, mode, percent, money, 0.0, equity, 1e9, goldSpec, currency = "USD")
        assertEquals("That risk works out at 100 lots. The most you can enter is 50 lots", at(cash, 1.0, 50_000.0, 1e6).error)
        assertEquals("That risk works out at 200 lots. The most you can enter is 50 lots", at(pct, 1.0, 0.0, 1e7).error)
        // One smallest order here would lose 5.00: a smaller budget is refused, not raised to it.
        assertEquals("That risk is too small. The smallest size, 0.01 lots, would risk $5.00", at(cash, 1.0, 4.99, 1000.0).error)
        assertEquals(0.01, at(cash, 1.0, 5.0, 1000.0).lots, 0.0)
        // A saved 8% was cut to 5% before. It is refused, not cut, and never used as it is.
        for (over in listOf(5.01, 8.0, 30.0)) at(pct, over, 0.0, 1000.0).let { assertEquals("The most you can risk here is 5%", it.error); assertEquals(0.0, it.lots, 0.0) }
        assertEquals("The least you can risk here is 0.05%", at(pct, 0.04, 0.0, 1e5).error)
        assertEquals(0.1, at(pct, 5.0, 0.0, 1000.0).lots, 0.0)
        assertEquals("Enter how much to risk", at(cash, 1.0, 0.0, 1000.0).error)
    }

    @Test
    fun aSavedSizeThatWasClearedStopsTheOrderAndSaysWhy() {
        val why = OrderSize.spoiledWords(50.0, goldSpec)
        assertEquals("Your saved size was 50 lots, the most this market allows. Set it again to use it", why)
        val p = OrderTicketMath.calculate(true, "market", 2599.80, 2600.0, null, 2595.0, 2615.0, OrderTicketMath.SizingMode.FIXED_LOTS, 1.0, 0.0, 50.0, 1e6, 1e6, goldSpec, lotsCleared = why)
        assertEquals(why, p.error); assertEquals(0.0, p.lots, 0.0)
    }

    @Test
    fun withTheLimitsNotKnownNothingIsGuessed() {
        val p = plan(spec = OrderSize.undescribed("NEWMKT"), mode = OrderTicketMath.SizingMode.FIXED_LOTS, lots = 250.0)
        assertNull(p.error)
        assertEquals(250.0, p.lots, 0.0)
    }
}
