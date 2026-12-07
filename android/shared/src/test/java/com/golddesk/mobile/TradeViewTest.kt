package com.golddesk.mobile

import com.golddesk.mobile.data.ChannelRules
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.TakeProfitStep
import com.golddesk.mobile.ui.TradeView
import com.golddesk.mobile.ui.signed
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TradeViewTest {
    private val gold = CoreSpec("XAUUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 0.74)

    @Test
    fun pipsArePositiveInTheTradesFavour() {
        assertEquals(40.0, TradeView.pips(true, 2350.0, 2354.0, 0.1)!!, 1e-9)
        assertEquals(-40.0, TradeView.pips(false, 2350.0, 2354.0, 0.1)!!, 1e-9)
        assertNull(TradeView.pips(true, 2350.0, 0.0, 0.1))
    }

    @Test
    fun cashAtTheStopIsALossForABuyBelowEntry() {
        // 6.00 of gold at 0.74 per 0.01 tick for 0.04 lots.
        assertEquals(-17.76, TradeView.cashAt(true, 2354.10, 2348.10, 0.04, gold)!!, 1e-6)
        assertEquals(17.76, TradeView.cashAt(false, 2354.10, 2348.10, 0.04, gold)!!, 1e-6)
    }

    @Test
    fun theNextTargetIsTheFirstPriceHasNotReached() {
        val targets = listOf(2358.0, 2366.0, 2375.0)
        assertEquals(TradeView.Target(2, 2366.0), TradeView.nextTarget(true, 2362.4, targets))
        assertEquals(TradeView.Target(1, 2358.0), TradeView.nextTarget(true, 2356.0, targets))
        assertNull(TradeView.nextTarget(true, 2380.0, targets))
        assertEquals(TradeView.Target(2, 2360.0), TradeView.nextTarget(false, 2362.7, listOf(2365.0, 2360.0)))
    }

    @Test
    fun thePlanStepIsSaidInWords() {
        val rules = ChannelRules(takeProfitPlan = listOf(TakeProfitStep(1, 50.0, "breakeven"), TakeProfitStep(2, 30.0, "previous_target"), TakeProfitStep(3, 0.0, "keep")))
        assertEquals("close 50%, stop to breakeven", TradeView.planAt(rules, 1))
        assertEquals("close 30%, stop to TP1", TradeView.planAt(rules, 2))
        assertNull(TradeView.planAt(rules, 3))
        assertNull(TradeView.planAt(null, 1))
    }

    @Test
    fun signedUsesATrueMinusAndNeverSignsZero() {
        assertEquals("+12.40", signed(12.4))
        assertEquals("−3.10", signed(-3.1))
        assertEquals("0.00", signed(-0.001))
        assertEquals("+41.0 pips", TradeView.pipText(41.0))
    }
    @Test fun liveNetKeepsBrokerSwapAndCommissionInCardsAndTotals() {
        val p = com.golddesk.mobile.data.CorePosition(ticket = 1, symbol = "XAUUSD", volume = .1,
            priceOpen = 2000.0, profit = 10.0, swap = -1.0, commission = -2.0)
        val trade = com.golddesk.mobile.data.ManagedTrade.from(p)
        val quote = com.golddesk.mobile.data.CoreTick("XAUUSD", 1000, 2002.0, 2002.2)
        assertEquals(17.0, com.golddesk.mobile.ui.liveNet(trade, CoreSpec(), quote, 1000)!!, 1e-9)
        assertEquals(7.0, trade.net, 1e-9)
    }

    @Test fun fastManageActionsOfferBreakevenWhenAvailableAndTakeProfitOnlyInProfit() {
        val winning = com.golddesk.mobile.data.ManagedTrade.from(
            com.golddesk.mobile.data.CorePosition(ticket = 10, symbol = "XAUUSD", side = "buy", volume = 0.01,
                priceOpen = 3612.0, sl = 3607.0, tp = 3623.0, profit = 5.17)
        )
        val freshWinQuote = com.golddesk.mobile.data.CoreTick("XAUUSD", 10_000, 3617.17, 3617.37)
        val both = TradeView.fastActions(winning, gold, freshWinQuote, 10_000, 5.17)
        assertEquals(3612.0, both.breakevenPrice!!, 1e-9)
        assertEquals(5.17, both.takeProfit!!, 1e-9)

        // Already at breakeven: no BE button, still offers Take profit while in profit.
        val alreadyBe = winning.copy(sl = 3612.0)
        val tpOnly = TradeView.fastActions(alreadyBe, gold, freshWinQuote, 10_000, 5.17)
        assertNull(tpOnly.breakevenPrice)
        assertEquals(5.17, tpOnly.takeProfit!!, 1e-9)

        // In drawdown: neither fast BE nor Take profit is offered.
        val losingQuote = com.golddesk.mobile.data.CoreTick("XAUUSD", 10_000, 3610.0, 3610.2)
        val neither = TradeView.fastActions(winning, gold, losingQuote, 10_000, -2.0)
        assertNull(neither.breakevenPrice)
        assertNull(neither.takeProfit)

        // Pending order: never offers active fast actions.
        val pending = winning.copy(pending = true)
        val nonePending = TradeView.fastActions(pending, gold, freshWinQuote, 10_000, 5.17)
        assertNull(nonePending.breakevenPrice)
        assertNull(nonePending.takeProfit)
    }

}
