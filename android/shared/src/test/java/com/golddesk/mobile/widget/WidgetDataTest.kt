package com.golddesk.mobile.widget

import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.EngineStatus
import com.golddesk.mobile.data.TodayState
import com.golddesk.mobile.ui.moneyWords
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WidgetDataTest {
    @Test
    fun noPositionsGivesAnEmptySnapshot() {
        val s = WidgetData.fromState(CoreState(equity = 10_240.0, currency = "GBP"), connected = true, nowMs = 1_000)
        assertEquals(10_240.0, s.equity, 1e-9)
        assertEquals("GBP", s.currency)
        assertEquals(null, s.today)
        assertFalse(s.armed)
        assertTrue(s.connected)
        assertEquals(0.0, s.lossUsed, 1e-9)
        assertEquals(0.0, s.lossLimit, 1e-9)
        assertEquals(0.0, s.openNet, 1e-9)
        assertTrue(s.rows.isEmpty())
        assertEquals(0, s.moreRows)
        assertEquals(1_000L, s.atMs)
    }

    @Test
    fun oneOpenTradeBecomesOneRow() {
        val p = CorePosition(symbol = "XAUUSD", side = "sell", volume = 0.02, profit = -3.5, swap = -0.5, commission = -0.25, timeOpen = 100, sl = 3880.0)
        val s = WidgetData.fromState(CoreState(positions = listOf(p)), connected = true, nowMs = 5)
        assertEquals(1, s.rows.size)
        assertEquals(0, s.moreRows)
        val row = s.rows[0]
        assertEquals("XAUUSD", row.symbol)
        assertFalse(row.buy)
        assertEquals(0.02, row.lots, 1e-9)
        assertEquals(-4.25, row.net, 1e-9)
        assertFalse(row.noStop)
        assertEquals(-4.25, s.openNet, 1e-9)
    }

    @Test
    fun tenOpenTradesShowTheNewestEightAndCountTheRest() {
        // Passed in a shuffled order: the widget must sort by time open, not by list position.
        val order = listOf(4, 9, 1, 10, 6, 2, 8, 3, 7, 5)
        val positions = order.map { i -> CorePosition(symbol = "SYM$i", profit = 1.0, timeOpen = i * 1_000L, sl = 1.0) }
        val s = WidgetData.fromState(CoreState(positions = positions), connected = true, nowMs = 5)
        assertEquals(8, s.rows.size)
        assertEquals(2, s.moreRows)
        assertEquals(listOf("SYM10", "SYM9", "SYM8", "SYM7", "SYM6", "SYM5", "SYM4", "SYM3"), s.rows.map { it.symbol })
        assertEquals(10.0, s.openNet, 1e-9)
    }

    @Test
    fun aTradeWithoutAStopIsMarked() {
        val withStop = CorePosition(symbol = "XAUUSD", sl = 3880.0, timeOpen = 5)
        val noStop = CorePosition(symbol = "BTCUSD", sl = 0.0, timeOpen = 10)
        val s = WidgetData.fromState(CoreState(positions = listOf(withStop, noStop)), connected = true, nowMs = 5)
        assertEquals(listOf("BTCUSD", "XAUUSD"), s.rows.map { it.symbol })
        assertEquals(listOf(true, false), s.rows.map { it.noStop })
    }

    @Test
    fun armedAndDisarmedFollowTheEngine() {
        assertTrue(WidgetData.fromState(CoreState(engine = EngineStatus(armed = true)), true, 0).armed)
        assertFalse(WidgetData.fromState(CoreState(engine = EngineStatus(armed = false)), true, 0).armed)
    }

    @Test
    fun todayAndTheLossGuardComeFromTheDaysStart() {
        val s = WidgetData.fromState(
            CoreState(equity = 991.8, today = TodayState(startEquity = 1_000.0, lossLimitPct = 2.5)),
            connected = true,
            nowMs = 0,
        )
        assertEquals(-8.2, s.today!!, 1e-9)
        assertEquals(8.2, s.lossUsed, 1e-9)
        assertEquals(25.0, s.lossLimit, 1e-9)
    }

    @Test
    fun aLossLimitReachedShowsTheUsedAmountAboveTheLimit() {
        val s = WidgetData.fromState(
            CoreState(equity = 970.0, today = TodayState(startEquity = 1_000.0, lossLimitPct = 2.5)),
            connected = true,
            nowMs = 0,
        )
        assertEquals(30.0, s.lossUsed, 1e-9)
        assertEquals(25.0, s.lossLimit, 1e-9)
        assertEquals("Stopped for today", WidgetWords.guardLine(s))
    }

    @Test
    fun noLossLimitMeansNoGuard() {
        val s = WidgetData.fromState(CoreState(equity = 970.0, today = TodayState(startEquity = 1_000.0)), true, 0)
        assertEquals(0.0, s.lossLimit, 1e-9)
        assertEquals("No daily limit set", WidgetWords.guardLine(s))
    }

    @Test
    fun equityLineHasTheCurrencyWhenThereIsOne() {
        assertEquals("£10,240.00", WidgetWords.equityLine(WidgetSnapshot(equity = 10_240.0, currency = "GBP")))
        assertEquals("10,240.00", WidgetWords.equityLine(WidgetSnapshot(equity = 10_240.0, currency = " ")))
    }

    @Test
    fun todayLineSaysOpenTheAppWhenTheEngineDoesNotKnow() {
        assertEquals("Today: open the app", WidgetWords.todayLine(WidgetSnapshot(today = null)))
        assertEquals(moneyWords(24.57, "") + " today", WidgetWords.todayLine(WidgetSnapshot(today = 24.57)))
        assertEquals(moneyWords(-2.13, "") + " today", WidgetWords.todayLine(WidgetSnapshot(today = -2.13)))
    }

    @Test
    fun stateLineSaysConnectionArmingAndCount() {
        assertEquals("Not connected", WidgetWords.stateLine(WidgetSnapshot(connected = false, armed = true)))
        assertEquals("Armed · nothing open", WidgetWords.stateLine(WidgetSnapshot(connected = true, armed = true)))
        assertEquals("Disarmed · nothing open", WidgetWords.stateLine(WidgetSnapshot(connected = true, armed = false)))
        val one = WidgetRow(symbol = "XAUUSD")
        assertEquals("Disarmed · 1 trade open", WidgetWords.stateLine(WidgetSnapshot(connected = true, rows = listOf(one))))
        assertEquals("Armed · 3 trades open", WidgetWords.stateLine(WidgetSnapshot(connected = true, armed = true, rows = listOf(one, one), moreRows = 1)))
        assertEquals("Armed · 2 trades open", WidgetWords.stateLine(WidgetSnapshot(connected = true, armed = true, moreRows = 2)))
    }

    @Test
    fun tradeRowSaysSideMarketLotsAndMoney() {
        val buy = WidgetRow(symbol = "XAUUSD", buy = true, lots = 0.02, net = 12.5)
        assertEquals("Buy XAUUSD 0.02 · " + moneyWords(12.5, ""), WidgetWords.tradeRow(buy))
        val sell = WidgetRow(symbol = "BTCUSD", buy = false, lots = 0.1, net = -3.0, noStop = true)
        assertEquals("Sell BTCUSD 0.10 · " + moneyWords(-3.0, "") + " · no stop", WidgetWords.tradeRow(sell))
    }

    @Test
    fun guardLineSaysUsedOfLimitOrStopped() {
        assertEquals("No daily limit set", WidgetWords.guardLine(WidgetSnapshot(lossUsed = 8.2, lossLimit = 0.0)))
        assertEquals("8.20 of 25.00 used today", WidgetWords.guardLine(WidgetSnapshot(lossUsed = 8.2, lossLimit = 25.0)))
        assertEquals("0.00 of 25.00 used today", WidgetWords.guardLine(WidgetSnapshot(lossUsed = 0.0, lossLimit = 25.0)))
        assertEquals("Stopped for today", WidgetWords.guardLine(WidgetSnapshot(lossUsed = 25.0, lossLimit = 25.0)))
        assertEquals("Stopped for today", WidgetWords.guardLine(WidgetSnapshot(lossUsed = 30.0, lossLimit = 25.0)))
    }

    @Test
    fun ageLineSaysHowOldTheNumbersAre() {
        val atMs = 13 * 3_600_000L + 7 * 60_000L // 13:07 UTC
        assertEquals("Open the app to connect an account", WidgetWords.ageLine(0L, atMs))
        assertEquals("", WidgetWords.ageLine(atMs, atMs))
        assertEquals("", WidgetWords.ageLine(atMs, atMs + 119_999L))
        assertEquals("Stale · updated 2 min ago", WidgetWords.ageLine(atMs, atMs + 120_000L))
        assertEquals("Stale · updated 29 min ago", WidgetWords.ageLine(atMs, atMs + 29 * 60_000L))
        assertEquals("Stale · updated 3 h ago", WidgetWords.ageLine(atMs, atMs + 3 * 3_600_000L + 5 * 60_000L))
        assertEquals("Stale · open the app", WidgetWords.ageLine(atMs, atMs + 25 * 3_600_000L))
        assertFalse(WidgetWords.stale(atMs, atMs + 119_999L))
        assertTrue(WidgetWords.stale(atMs, atMs + 120_000L))
        assertFalse(WidgetWords.stale(0L, atMs))
    }

    private val now = 50_000_000L
    private fun live(used: Double = 0.0, limit: Double = 100.0, armed: Boolean = true, connected: Boolean = true, atMs: Long = now) =
        WidgetSnapshot(lossUsed = used, lossLimit = limit, armed = armed, connected = connected, atMs = atMs)

    @Test
    fun statusIsTheMostUrgentWord() {
        assertEquals("Armed" to StatusTone.GOOD, WidgetWords.status(live(), now))
        assertEquals("Off" to StatusTone.MUTED, WidgetWords.status(live(armed = false), now))
        assertEquals("Blocked" to StatusTone.ALARM, WidgetWords.status(live(used = 100.0), now))
        assertEquals("Offline" to StatusTone.MUTED, WidgetWords.status(live(connected = false), now))
        assertEquals("Stale" to StatusTone.WARN, WidgetWords.status(live(used = 100.0, atMs = now - 5 * 60_000L), now))
    }

    @Test
    fun guardAmountShowsTheLossAgainstTheLimit() {
        assertEquals("−71.00 of 100.00 today", WidgetWords.guardAmount(live(used = 71.0)))
        assertEquals("−71 of 100 today", WidgetWords.guardAmount(live(used = 71.0), cents = false))
        assertEquals("0.00 of 100.00 today", WidgetWords.guardAmount(live(used = 0.0)))
        assertEquals("No daily loss limit", WidgetWords.guardAmount(live(limit = 0.0)))
    }

    @Test
    fun guardSplitsTheLossFromTheLimitForTheBigAndSmallText() {
        assertEquals("−71.00", WidgetWords.guardUsed(live(used = 71.0)))
        assertEquals(" of 100 today", WidgetWords.guardOf(live(used = 71.0), cents = false))
        assertEquals("0.00", WidgetWords.guardUsed(live(used = 0.0)))
        assertEquals("", WidgetWords.guardUsed(live(limit = 0.0)))
        assertEquals("", WidgetWords.guardOf(live(limit = 0.0)))
        // A narrow card drops the day's count so the streak is never cut off.
        val streak = WidgetSnapshot(losses = 3, lossStreak = 2)
        assertEquals("2 losses in a row · 3 today", WidgetWords.streakLine(streak))
        assertEquals("2 losses in a row", WidgetWords.streakLine(streak, short = true))
    }

    @Test
    fun streakAndTradingLines() {
        assertEquals("No losing trades today", WidgetWords.streakLine(WidgetSnapshot()))
        assertEquals("1 losing trade today", WidgetWords.streakLine(WidgetSnapshot(losses = 1, lossStreak = 1)))
        assertEquals("3 losing trades today", WidgetWords.streakLine(WidgetSnapshot(losses = 3, lossStreak = 1)))
        assertEquals("3 losses in a row · 4 today", WidgetWords.streakLine(WidgetSnapshot(losses = 4, lossStreak = 3)))
        assertEquals("Trading armed", WidgetWords.tradingLine(live()))
        assertEquals("Trading off: arm it in the app", WidgetWords.tradingLine(live(armed = false)))
        assertEquals("Not connected", WidgetWords.tradingLine(live(connected = false)))
        assertEquals("Blocked: copied and strategy trades stopped", WidgetWords.tradingLine(live(used = 120.0)))
        assertEquals("Blocked: no new trades today", WidgetWords.tradingLine(live(used = 120.0).copy(lossLimitAll = true)))
    }

    @Test
    fun closedTodayIsTodayLessWhatIsOpen() {
        assertEquals(-71.0, WidgetWords.closedToday(WidgetSnapshot(today = -71.0, openNet = 0.0))!!, 1e-9)
        assertEquals(30.0, WidgetWords.closedToday(WidgetSnapshot(today = 42.0, openNet = 12.0))!!, 1e-9)
        assertEquals(null, WidgetWords.closedToday(WidgetSnapshot(today = null)))
    }

    @Test
    fun fromStateCarriesTheLossCounts() {
        val state = CoreState(today = TodayState(losses = 4, lossStreak = 3, lossLimitAll = true))
        val s = WidgetData.fromState(state, connected = true, nowMs = 1L)
        assertEquals(4, s.losses)
        assertEquals(3, s.lossStreak)
        assertTrue(s.lossLimitAll)
    }
}
