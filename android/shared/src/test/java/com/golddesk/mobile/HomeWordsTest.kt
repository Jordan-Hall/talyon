package com.golddesk.mobile

import com.golddesk.mobile.data.CalendarReading
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreLeg
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.data.CorePlan
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.DailyTargetState
import com.golddesk.mobile.data.TodayState
import com.golddesk.mobile.ui.LossGuard
import com.golddesk.mobile.ui.HomeWords
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HomeWordsTest {
    @Test
    fun todayIsOnlyShownWhenTheEngineRecordedTheDaysStart() {
        assertNull(HomeWords.todayChange(CoreState(equity = 1_050.0)))
        assertNull(HomeWords.todayChange(CoreState(equity = 1_050.0, dailyTarget = DailyTargetState(startEquity = 0.0))))
        assertEquals(50.0, HomeWords.todayChange(CoreState(equity = 1_050.0, dailyTarget = DailyTargetState(startEquity = 1_000.0)))!!, 1e-9)
    }

    @Test
    fun todayComesFromTheDaysStartWhateverTheDailyTargetIs() {
        assertEquals(-20.0, HomeWords.todayChange(CoreState(equity = 980.0, today = TodayState(startEquity = 1_000.0)))!!, 1e-9)
        assertNull(HomeWords.todayChange(CoreState(equity = 980.0, today = TodayState(startEquity = 0.0))))
    }

    @Test
    fun aWaitingSignalSaysItsMarketAndWhereItEnters() {
        fun p(vararg entries: Double) = CorePending(plan = CorePlan(symbol = "XAUUSD", legs = entries.map { CoreLeg(entry = it) }))
        assertEquals("Gold 3858.00–3862.00", HomeWords.waitingLine(p(3862.0, 3858.0), "Gold"))
        assertEquals("Gold 3858.00", HomeWords.waitingLine(p(3858.0), "Gold"))
        assertEquals("Gold at market", HomeWords.waitingLine(p(0.0), "Gold"))
        assertEquals("now", HomeWords.ago(1_000, 30_000))
        assertEquals("2 min", HomeWords.ago(0, 150_000))
        assertEquals("3 h", HomeWords.ago(0, 3 * 3_600_000L + 5))
    }

    @Test
    fun theRiskGuardSaysWhatStopsAndWhen() {
        val part = LossGuard.guard(-8.2, 991.8, 2.5)!!
        assertEquals(25.0, part.limit, 1e-9)
        assertEquals("New trades stop for the day at −£25.00. Starts again at 00:00 UTC.", HomeWords.guardRule(part, true, 2.5, "GBP"))
        val full = LossGuard.guard(-30.0, 970.0, 2.5)!!
        assertEquals("Reached. No new copied and strategy trades until 00:00 UTC.", HomeWords.guardRule(full, false, 2.5, "GBP"))
        assertEquals("New trades stop for the day once it is down 2.5%. Starts again at 00:00 UTC.", HomeWords.guardRule(null, true, 2.5, ""))
        assertNull(HomeWords.lossesLine(0, 0))
        assertEquals("1 losing trade today", HomeWords.lossesLine(1, 1))
        assertEquals("3 losing trades today, 2 in a row", HomeWords.lossesLine(3, 2))
    }

    @Test
    fun anOpenTradeSaysWhereItsStopAndTargetStand() {
        val spec = CoreSpec(symbol = "XAUUSD", digits = 2, tickSize = 0.01, tickValue = 0.75)
        val sell = CorePosition(symbol = "XAUUSD", side = "sell", volume = 0.01, priceOpen = 3900.0, sl = 3880.0, tp = 3860.0)
        assertEquals("Stop locks +200.0 pips, +15.00 · target 100.0 pips away", HomeWords.tradeLine(sell, spec, 3870.0))
        assertEquals("No stop · no target", HomeWords.tradeLine(sell.copy(sl = 0.0, tp = 0.0), spec, 3870.0))
    }

    @Test
    fun openProfitCountsSwapAndCommission() {
        val s = CoreState(positions = listOf(CorePosition(profit = 10.0, swap = -1.0, commission = -0.5), CorePosition(profit = -3.0)))
        assertEquals(5.5, HomeWords.openProfit(s), 1e-9)
    }

    @Test
    fun theDeskLineSaysWhatIsOpenInWords() {
        assertEquals("Nothing open and no signal waiting.", HomeWords.deskLine(0, 0, 0))
        assertEquals("1 open trade · 2 signals waiting", HomeWords.deskLine(1, 0, 2))
        assertEquals("3 open trades · 1 pending order", HomeWords.deskLine(3, 1, 0))
    }

    @Test
    fun countdownReadsInDaysThenAClockThenLive() {
        val hour = 3_600_000L
        assertEquals("Starts in 2 d 4 h", HomeWords.countdown(52 * hour + 5_000, hour))
        assertEquals("Starts in 03:12:09", HomeWords.countdown((3 * 3600 + 12 * 60 + 9) * 1000L, hour))
        assertEquals("Live now", HomeWords.countdown(-10 * 60_000L, hour))
        assertEquals("Ended", HomeWords.countdown(-2 * hour, hour))
    }

    @Test
    fun newsKeepsUpcomingHighImpactNearestFirstAndFiltersByCurrency() {
        val events = listOf(
            CalendarReading(name = "CPI", currency = "USD", importance = "High", secondsAway = 7_200),
            CalendarReading(name = "PMI", currency = "EUR", importance = "Medium", secondsAway = 60),
            CalendarReading(name = "GDP", currency = "gbp", importance = "high", secondsAway = 600),
            CalendarReading(name = "NFP", currency = "USD", importance = "High", released = true, secondsAway = -60),
        )
        val high = HomeWords.upcomingHigh(events)
        assertEquals(listOf("GDP", "CPI"), high.map { it.name })
        assertEquals(listOf("All", "GBP", "USD"), HomeWords.currencies(high))
        assertEquals(listOf("CPI"), HomeWords.forCurrency(high, "USD", 4).map { it.name })
        assertEquals(listOf("GDP"), HomeWords.forCurrency(high, "All", 1).map { it.name })
    }
    @Test
    fun theStatusSentenceSaysArmedThenWhatIsOpenAndWaiting() {
        assertEquals("Armed. 2 trades open, 1 signal waiting.", HomeWords.statusLine(true, true, true, 2, 0, 1))
        assertEquals("Disarmed. Nothing open, no signal waiting.", HomeWords.statusLine(true, true, false, 0, 0, 0))
        assertEquals("Armed. 1 trade open, 2 pending orders, 3 signals waiting.", HomeWords.statusLine(true, true, true, 1, 2, 3))
        assertEquals("Disarmed. 1 pending order, no signal waiting.", HomeWords.statusLine(true, true, false, 0, 1, 0))
        // Before the first read of the signals, nothing is said about them.
        assertEquals("Armed. Nothing open.", HomeWords.statusLine(true, true, true, 0, 0, null))
        assertEquals("Not connected to your broker.", HomeWords.statusLine(true, false, true, 2, 0, 1))
        assertEquals("No account connected.", HomeWords.statusLine(false, false, false, 0, 0, null))
    }

    @Test
    fun theLossLimitReadsInMoneyWithTheCurrencySign() {
        assertEquals("Today's loss limit £4.10 of £9.58", HomeWords.lossLimitLine(4.1, 9.58, "GBP"))
        assertEquals("Today's loss limit \$0.00 of \$1,250.00", HomeWords.lossLimitLine(0.0, 1250.0, "usd"))
        assertEquals("Today's loss limit 4.10 CHF of 9.58 CHF", HomeWords.lossLimitLine(4.1, 9.58, "CHF"))
        assertEquals("Today's loss limit 4.10 of 9.58", HomeWords.lossLimitLine(4.1, 9.58, ""))
    }

    @Test
    fun nextNewsIsOneLineForTheNearestHighImpactReleaseAndWarnsInsideHalfAnHour() {
        val now = 1_000_000_000_000L
        fun at(minutes: Long) = (now + minutes * 60_000) / 1000.0
        val events = listOf(
            CalendarReading(name = "CPI", currency = "USD", importance = "High", timestamp = at(12)),
            CalendarReading(name = "PMI", currency = "EUR", importance = "Medium", timestamp = at(2)),
            CalendarReading(name = "NFP", currency = "USD", importance = "High", released = true, timestamp = at(1)),
            CalendarReading(name = "GDP", currency = "GBP", importance = "high", timestamp = at(-5)),
            CalendarReading(name = "BoE rate", currency = "GBP", importance = "high", timestamp = at(180)),
        )
        assertEquals(HomeWords.NextNews("US CPI in 12 min", true), HomeWords.nextNews(events, now))
        // Timed from the release, so it counts down between calendar reads and passes.
        assertEquals(HomeWords.NextNews("UK BoE rate in 2 h", false), HomeWords.nextNews(events, now + 60 * 60_000))
        assertEquals(false, HomeWords.nextNews(listOf(events[0]), now - 20 * 60_000)!!.soon)
        assertEquals("US CPI in 30 min", HomeWords.nextNews(listOf(events[0]), now - 18 * 60_000)!!.text)
        assertEquals(true, HomeWords.nextNews(listOf(events[0]), now - 18 * 60_000)!!.soon)
        assertNull(HomeWords.nextNews(events.take(4), now + 60 * 60_000))
        assertEquals("in 1 min", HomeWords.inTime(5_000))
        assertEquals("in 2 d", HomeWords.inTime(2 * 86_400_000L + 1))
    }

    @Test fun aPercentLimitKeepsItsPercentAfterMoneyIsPaidIn() {
        // 400 lost of 10,000, then 10,000 in: 400 is what was lost, and the day is still 4% down.
        val s = CoreState(equity = 19_600.0, today = TodayState(startEquity = 20_000.0, shareStart = 19_600.0 / 0.96, lossLimitPct = 3.0))
        assertEquals(-400.0, HomeWords.todayChange(s)!!, 1e-9)
        val g = LossGuard.guard(HomeWords.limitChange(s), s.equity, 3.0)!!
        assertEquals(1f, g.usedPct)
        assertEquals("Today's loss limit: down 4.0% of 3%", HomeWords.lossPercentLine(g, 3.0))
        assertEquals("Reached. No new trades until 00:00 UTC.", HomeWords.guardRule(g, true, 3.0, "USD", s.today!!.moneyMoved))
        // Nothing moved, or an engine from before this: as it was.
        for (share in listOf(0.0, 20_000.0)) assertEquals(-400.0, HomeWords.limitChange(s.copy(today = s.today!!.copy(shareStart = share)))!!, 1e-9)
    }
}
