package com.golddesk.mobile.chart

import com.golddesk.mobile.data.*
import org.junit.Assert.*
import org.junit.Test

class ChartUpgradesTest {
    private val goldSpec = CoreSpec(
        symbol = "XAUUSD",
        digits = 2,
        point = 0.01,
        tickSize = 0.01,
        tickValue = 1.0,
        volumeMin = 0.01,
        volumeStep = 0.01,
        volumeMax = 50.0,
        marginPerLot = 250.0,
    )

    @Test
    fun ghostBracketComputesLotsRiskAndRr() {
        val draft = BracketDraft(isBuy = true, entry = 2650.0, sl = 2645.0, tp1 = 2660.0, tp2 = 2670.0, riskPct = 1.0)
        val m = ChartBracketPlanner.evaluate(draft, goldSpec, equity = 10_000.0)
        assertTrue(m.valid)
        assertNull(m.error)
        // 5.0 price distance = 500 ticks * $1/tick = $500/lot. 1% of $10,000 = $100 -> 0.20 lots.
        assertEquals(0.20, m.lots, 1e-4)
        assertEquals(100.0, m.riskCash, 1e-2)
        assertEquals(2.0, m.rrTp1, 1e-3)
        assertEquals(4.0, m.rrTp2!!, 1e-3)
        assertEquals(50.0, m.estimatedMargin, 1e-2)

        val flipped = draft.flipped()
        assertFalse(flipped.isBuy)
        assertEquals(2655.0, flipped.sl, 1e-4)
        assertEquals(2640.0, flipped.tp1, 1e-4)
        assertEquals(2630.0, flipped.tp2!!, 1e-4)
    }

    @Test
    fun ghostBracketRejectsInvertedStopOrTp() {
        val badSl = BracketDraft(isBuy = true, entry = 2650.0, sl = 2655.0, tp1 = 2660.0)
        assertFalse(ChartBracketPlanner.evaluate(badSl, goldSpec, 10_000.0).valid)
        val badTp2 = BracketDraft(isBuy = true, entry = 2650.0, sl = 2645.0, tp1 = 2660.0, tp2 = 2655.0)
        assertFalse(ChartBracketPlanner.evaluate(badTp2, goldSpec, 10_000.0).valid)
    }

    @Test
    fun barReplaySimulatesPartialAutoBeAndTp2() {
        val bars = listOf(
            CoreBar(100, 2650.0, 2651.0, 2649.0, 2650.0, 100.0),
            CoreBar(200, 2650.0, 2661.0, 2649.5, 2660.0, 100.0), // hits TP1=2660 (50% partial + moves SL to BE 2650)
            CoreBar(300, 2660.0, 2672.0, 2658.0, 2670.0, 100.0), // hits TP2=2670
        )
        var s = BarReplaySession(startBalance = 10_000.0, pipSize = 0.1, pipValuePerLot = 10.0).start(bars, startAt = 1)
        s = s.placeMarket(isBuy = true, sl = 2645.0, tp1 = 2660.0, tp2 = 2670.0, riskPct = 1.0)
        assertEquals(1, s.openOrders.size)
        s = s.stepForward()
        assertEquals(1, s.closedTrades.size)
        assertEquals("TP1 partial", s.closedTrades.first().reason)
        assertEquals(2650.0, s.openOrders.first().sl, 1e-4) // auto-BE moved!
        s = s.stepForward()
        assertTrue(s.openOrders.isEmpty())
        assertEquals(2, s.closedTrades.size)
        assertEquals("TP2", s.closedTrades.last().reason)
        val stats = s.stats()
        assertTrue(stats.balance > 10_000.0)
        assertEquals(100.0, stats.winRatePct, 1e-3)
        assertEquals(100.0, stats.ruleAdherencePct, 1e-3)
    }

    @Test
    fun profitRadarDetectsOpposingChochAndImminentNews() {
        val pos = CorePosition(ticket = 42, symbol = "XAUUSD", side = "buy", volume = 0.20, priceOpen = 2640.0, sl = 2630.0, tp = 2680.0, profit = 120.0, timeOpen = 1000)
        val markup = Markup(
            symbol = "XAUUSD",
            timeframe = "M15",
            swings = listOf(Swing(index = 1, time = 1200, price = 2645.0, high = false, label = "HL")),
            structure = listOf(StructureEvent(index = 2, time = 1300, price = 2644.0, bullish = false, kind = "CHOCH")),
        )
        val signals = ProfitRadar.analyze(listOf(pos), markup, emptyList(), goldSpec, nowMs = 1_400_000L, symbolFilter = "XAUUSD")
        assertEquals(1, signals.size)
        assertTrue(signals.first().headline.contains("CHOCH"))
        assertNotNull(signals.first().suggestedSwingStop)
        assertTrue(signals.first().suggestedSwingStop!! > pos.sl)
        assertTrue(signals.first().canBankHalf)
        // The price is already under the swing: a buy's stop there would be above the market.
        val under = ProfitRadar.analyze(listOf(pos), markup, emptyList(), goldSpec, nowMs = 1_400_000L, symbolFilter = "XAUUSD", bid = 2641.0, ask = 2641.2)
        assertEquals(null, under.first().suggestedSwingStop)

        val news = listOf(CalendarReading(name = "US CPI", currency = "USD", importance = "high", timestamp = 1_500.0, released = false))
        val newsSig = ProfitRadar.analyze(listOf(pos), markup, news, goldSpec, nowMs = 1_000_000L, symbolFilter = "XAUUSD")
        assertEquals(1, newsSig.size)
        assertTrue(newsSig.first().headline.contains("US CPI"))
    }

    @Test
    fun propProgressAndFollowerLotScaling() {
        val rules = PropAccountRules(accountId = "a1", startBalance = 100_000.0, dailyDdLimitPct = 5.0, maxDdLimitPct = 10.0, profitTargetPct = 8.0, enabled = true)
        val prog = PropAccountMath.progress(rules, equity = 102_000.0, dayStartEquity = 103_000.0)
        assertEquals(25.0, prog.profitProgressPct, 0.1)
        assertTrue(prog.dailyDdRemainingCash > 4_000.0)

        val fRule = CopierFollowerRule(followerAccountId = "f1", enabled = true, mode = CopyScalingMode.EQUITY_RATIO.name, multiplier = 1.0)
        val fLots = PropAccountMath.followerLots(leaderLots = 1.0, leaderEquity = 100_000.0, followerEquity = 25_000.0, rule = fRule, spec = goldSpec)
        assertEquals(0.25, fLots, 1e-4)
    }

    @Test
    fun htfOverlayFindsBullishFvgAndEma() {
        val bars = listOf(
            CoreBar(100, 2600.0, 2605.0, 2598.0, 2602.0, 10.0),
            CoreBar(200, 2602.0, 2620.0, 2601.0, 2618.0, 20.0),
            CoreBar(300, 2618.0, 2625.0, 2612.0, 2622.0, 15.0), // low 2612 > bar[0].high 2605 => bullish FVG
            CoreBar(400, 2622.0, 2628.0, 2619.0, 2626.0, 12.0),
            CoreBar(500, 2626.0, 2630.0, 2624.0, 2629.0, 11.0),
        )
        val res = HtfOverlayCalculator.compute("H1", bars)
        assertTrue(res.zones.any { it.kind == "FVG" && it.bullish && it.bottom == 2605.0 && it.top == 2612.0 })
        assertEquals(5, res.ema50.size)
    }
}
