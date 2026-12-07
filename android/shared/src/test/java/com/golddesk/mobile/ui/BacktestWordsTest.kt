package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.BacktestCosts
import com.golddesk.mobile.data.BucketStats
import com.golddesk.mobile.data.SessionSplit
import com.golddesk.mobile.data.Session
import com.golddesk.mobile.data.Strategy
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BacktestWordsTest {
    private val json = Json { ignoreUnknownKeys = true }
    private val split = SessionSplit(
        sessions = listOf(
            BucketStats("asia", "Asia (22:00-07:00)", trades = 6, wins = 2, losses = 4, totalR = -2.5, averageR = -2.5 / 6),
            BucketStats("london", "London (07:00-16:30)", trades = 10, wins = 6, losses = 4, totalR = 4.0, averageR = 0.4),
        ),
        blocks = listOf(BucketStats("block_0", "00:00-07:00", trades = 6, totalR = -2.5)),
        days = listOf(BucketStats("mon", "Monday", trades = 5, wins = 1, losses = 4, totalR = -1.0), BucketStats("tue", "Tuesday")),
        suggestedUkHours = listOf(6, 6, 6, 6, 6, 0, 0),
    )
    private val result = Backtest(trades = 16, bySession = split)

    @Test fun rowsShowSignAndArrowNotColourAlone() {
        assertEquals("▲ +4.00R", BacktestWords.r(4.0))
        assertEquals("▼ −2.50R", BacktestWords.r(-2.5))
        assertEquals("0.00R", BacktestWords.r(0.001))
        assertEquals("10 · 60% won · avg ▲ +0.40R", BacktestWords.detail(split.sessions[1]))
        assertEquals("No trades", BacktestWords.detail(split.days[1]))
    }

    @Test fun sessionsThatLostAreNamed() {
        assertEquals(listOf("Asia", "Monday"), BacktestWords.losers(result))
        assertEquals("▲ Lost in Asia and Monday.", BacktestWords.losersLine(result))
        assertNull(BacktestWords.losersLine(Backtest(trades = 3)))
    }

    @Test fun tradeOnlyTheseHoursSavesAnOffUntestedCopy() {
        val st = Strategy(id = "s1", name = "Gold breakout", enabled = true, alert = true, evidence = JsonPrimitive("old"),
            session = Session(startMinute = 480, endMinute = 1020))
        val copy = BacktestWords.hoursCopy(st, split.suggestedUkHours!!, id = "s2")
        assertEquals("s2", copy.id)
        assertEquals("Gold breakout, best hours", copy.name)
        assertFalse(copy.enabled)
        assertFalse(copy.alert)
        assertNull(copy.evidence)
        assertEquals(listOf(6, 6, 6, 6, 6, 0, 0), copy.session.ukHours)
        assertEquals(0, copy.session.startMinute)
        assertEquals(listOf(true, true, true, true, true, false, false), copy.session.days)
        assertTrue(BacktestWords.hoursOffer(result).startsWith("Keeps "))
        assertTrue(BacktestWords.hoursOffer(Backtest()).startsWith("No hours made money"))
    }

    @Test fun anOlderEngineResultReadsWithAnEmptySplit() {
        val old = json.decodeFromString(Backtest.serializer(), """{"id":"x","trades":2,"total_r":1.5}""")
        assertTrue(old.bySession.sessions.isEmpty())
        assertNull(old.bySession.suggestedUkHours)
        val new = json.decodeFromString(Backtest.serializer(),
            """{"trades":1,"by_session":{"sessions":[{"key":"asia","label":"Asia (22:00-07:00)","trades":1,"total_r":-1.0}],"blocks":[],"days":[],"suggested_uk_hours":[4,4,4,4,4,0,0]}}""")
        assertEquals(-1.0, new.bySession.sessions[0].totalR, 1e-9)
        assertEquals(listOf(4, 4, 4, 4, 4, 0, 0), new.bySession.suggestedUkHours)
    }

    @Test fun theVerdictSaysWhichCostsWereCharged() {
        assertEquals("an assumed spread and slippage", StrategyLabWords.costsCharged(Backtest()))
        val swapped = Backtest(costs = BacktestCosts(swapLong = -45.0), swapR = -0.4)
        assertEquals("an assumed spread, slippage and swap (▼ −0.40R)", StrategyLabWords.costsCharged(swapped))
        val all = Backtest(costs = BacktestCosts(commissionPerLotSide = 3.5), swapR = -0.2, commissionR = 0.1)
        assertEquals("an assumed spread, slippage, swap and commission (▼ −0.30R)", StrategyLabWords.costsCharged(all))
        val read = json.decodeFromString(Backtest.serializer(),
            """{"trades":1,"costs":{"commission_per_lot_side":0,"swap_long":-45,"swap_short":15,"swap_unit":"money","triple_swap_day":2,"weekend_swap":false},"swap_r":-0.18,"sample":[{"time":1,"side":"buy","entry":1,"exit":2,"stop":0.5,"target":2,"r":2,"reason":"x","outcome":"target","entry_time":2,"exit_time":9,"lots":0.1}]}""")
        assertEquals(-45.0, read.costs!!.swapLong, 1e-9)
        assertEquals(9L, read.sample[0].exitTime)
    }

    @Test fun theBadgeSaysWhatTheExitsWereReadFrom() {
        assertEquals("Bars only", BacktestWords.quality(Backtest()))
        assertEquals("M1 path", BacktestWords.quality(Backtest(dataQuality = "m1")))
        assertEquals("Real ticks", BacktestWords.quality(Backtest(dataQuality = "ticks")))
        val capped = Backtest(dataNote = "The tested span is longer than 200000 minutes, so it was read as whole candles.")
        // the note shows on its own under the badge, not inside the hint
        assertEquals("The tested span is longer than 200000 minutes, so it was read as whole candles.", BacktestDepthWords.dataNote(capped))
        assertFalse(BacktestWords.qualityHint(capped).contains("200000"))
        assertNull(BacktestDepthWords.dataNote(Backtest(dataNote = "  ")))
        assertEquals("bars", json.decodeFromString(Backtest.serializer(), "{}").dataQuality)
    }

    @Test fun moneyResultsReadWithSignArrowAndTheExportListsEveryTrade() {
        val m = com.golddesk.mobile.data.BacktestMoney(startBalance = 10_000.0, endBalance = 10_420.0, riskPct = 0.5, netProfit = 420.0, returnPct = 4.2,
            maxDrawdownPct = 3.1, maxDrawdownMoney = 312.0, sharpe = 1.2, sortino = -0.5, calmar = 0.9, sqn = 1.4, tradesSized = 12, tradesTooSmall = 2)
        assertEquals("10,000 → 10,420: ▲ +420 (▲ +4.20%)", BacktestWords.moneyHeadline(m))
        assertEquals("From 10,000 at 0.5% a trade", BacktestWords.moneyTitle(m))
        assertEquals("From 10,000 at 1% a trade, compounding", BacktestWords.moneyTitle(m.copy(riskPct = 1.0, compounding = true)))
        assertEquals("Largest drop ▼ −3.10% (▼ −312) from a high.", BacktestWords.drawdownLine(m))
        assertEquals("Sharpe 1.20 · Sortino −0.50 · Calmar 0.90 · SQN 1.40", BacktestWords.ratiosLine(m))
        assertTrue(BacktestWords.tooSmallLine(m)!!.startsWith("2 trades"))
        assertEquals("Below a high for up to 31 days. Longest losing run 3. Average ▲ +67 a trade.",
            BacktestWords.staminaLine(m.copy(maxDrawdownDays = 31.0, longestLosingStreak = 3, expectancy = 66.7)))
        // The engine says which currency the money is in: the account's, or USD from its own prices.
        val gbp = m.copy(currency = "GBP")
        assertEquals("£10,000 → £10,420: ▲ +£420 (▲ +4.20%)", BacktestWords.moneyHeadline(gbp))
        assertEquals("Largest drop ▼ −3.10% (▼ −£312) from a high.", BacktestWords.drawdownLine(gbp))
        assertEquals("From $10,000 at 0.5% a trade", BacktestWords.moneyTitle(m.copy(currency = "USD")))
        assertEquals("GBP", json.decodeFromString(com.golddesk.mobile.data.BacktestMoney.serializer(), """{"currency":"GBP"}""").currency)
        assertEquals("Mar 2026", BacktestWords.monthLabel(com.golddesk.mobile.data.MonthReturn(month = "2026-03")))
        val b = Backtest(symbol = "XAUUSD", trades = 3, sample = listOf(
            com.golddesk.mobile.data.BacktestTrade(time = 1_767_225_600, side = "buy", entry = 2001.375, exit = 1989.925, r = -1.145, reason = "BOS, retest", outcome = "stop",
                entryTime = 1_767_226_500, exitTime = 1_767_226_560, lots = 0.05, profit = -57.25, maeR = -1.145, mfeR = 0.0625)))
        val lines = BacktestWords.csv(b).trim().lines()
        assertEquals(4, lines.size)
        assertEquals("an engine without the money pass leaves the start blank", "start_balance,", lines[0])
        assertEquals("compounding,off", lines[1])
        assertTrue(lines[2].startsWith("signal_time_utc,entry_time_utc"))
        assertEquals("2026-01-01 00:00,2026-01-01 00:15,2026-01-01 00:16,XAUUSD,buy,2001.37500,1989.92500,0.00000,0.00000,0.05,-1.145,-57.25,-1.145,0.063,stop,\"BOS, retest\"", lines[3])
        assertEquals("The export holds the first 1 of the 3 trades.", BacktestWords.csvNote(b))
        // a newer engine lists every closed trade: no "first N" note
        assertNull(BacktestWords.csvNote(b.copy(tradesListedAll = true)))
        assertNull(BacktestWords.csvNote(b.copy(trades = b.sample.size)))
        assertEquals(10_000.0, json.decodeFromString(Backtest.serializer(), """{"money":{"start_balance":10000}}""").money.startBalance, 0.0)
        // the header carries the start balance and compounding the engine used
        val grown = BacktestWords.csv(b.copy(money = m.copy(startBalance = 2500.0, compounding = true))).lines()
        assertEquals(listOf("start_balance,2500.00", "compounding,on"), grown.take(2))
    }
}
