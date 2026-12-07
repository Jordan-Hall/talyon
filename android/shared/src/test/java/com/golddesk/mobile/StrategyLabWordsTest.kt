package com.golddesk.mobile

import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.LocalStrategies
import com.golddesk.mobile.data.Session
import com.golddesk.mobile.data.StopMode
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyStats
import com.golddesk.mobile.ui.StrategyLabWords
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StrategyLabWordsTest {
    private val btc = LocalStrategies.Preset.BTC

    @Test fun eachStrategyIsListedOnceWithThePresetsFirst() {
        val saved = listOf(
            LocalStrategies.strategy(btc, "BTCUSD").copy(enabled = true),
            Strategy(id = "s1", name = "Mine", symbols = listOf("XAUUSD"), timeframe = "M15"),
        )
        val rows = StrategyLabWords.rows(saved)
        assertEquals(listOf("h1_breakout", "gold_breakout_h1", "s1"), rows.map { it.id })
        assertTrue(rows[0].on)
        assertEquals("a preset never switched on here is still listed, off", false, rows[1].on)
        assertTrue(rows[1].unproven)
        assertTrue(rows[2].own)
    }

    @Test fun statusIsAShapeAndAWord() {
        assertEquals("○ Off", StrategyLabWords.status(false, true, null).text)
        assertEquals("▲ On, but the account is disarmed", StrategyLabWords.status(true, false, null).text)
        assertEquals("● Waiting for a signal", StrategyLabWords.status(true, true, StrategyStats(blocked = "NoSignalOnClosedBar")).text)
        assertEquals("● Running · 1 open", StrategyLabWords.status(true, true, StrategyStats(open = 1)).text)
        assertEquals("▲ Held by the quality gate", StrategyLabWords.status(true, true, StrategyStats(blocked = "Unproven")).text)
        assertEquals("◆ Alert · tells you, places nothing itself", StrategyLabWords.status(true, false, null, alert = true).text)
    }

    @Test fun aStrategySwitchedOffForNoLiveOrderFlowSaysSo() {
        val off = StrategyStats(notice = "BTC flow was switched off: it reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on again when it is back.", liveFlow = "down")
        assertEquals("▲ Off · no live order flow", StrategyLabWords.status(false, true, off).text)
        assertEquals(off.notice, StrategyLabWords.notice(off))
        val back = StrategyStats(notice = "Live order flow for Bitcoin is back. You can switch BTC flow on again now.", liveFlow = "live")
        assertEquals("▲ Off · live order flow is back", StrategyLabWords.status(false, true, back).text)
        assertEquals("▲ On · waiting for live order flow", StrategyLabWords.status(true, true, StrategyStats(liveFlow = "starting")).text)
        assertEquals("▲ On · waiting for live order flow", StrategyLabWords.status(true, true, StrategyStats(liveFlow = "live", blocked = StrategyLabWords.LIVE_FLOW_WAITING)).text)
        assertEquals("● Waiting for a signal", StrategyLabWords.status(true, true, StrategyStats(liveFlow = "live")).text)
        assertNull(StrategyLabWords.notice(StrategyStats(notice = " ")))
        val test = Backtest(flowNote = "Order flow in this test is estimated from volume: the live exchange feed is not replayed.")
        assertEquals(test.flowNote, com.golddesk.mobile.ui.BacktestDepthWords.flowNote(test))
        assertNull(com.golddesk.mobile.ui.BacktestDepthWords.flowNote(Backtest()))
    }

    @Test fun openAndClosedResultsNeverMix() {
        // The screenshot's "-78.12 GBP · 1/1 won · 1 open" summed an open loss with 30 days of closed wins.
        val stats = StrategyStats(open = 1, closed = 1, wins = 1, realised = 40.0, floating = -78.12, realisedToday = 0.0)
        assertEquals(listOf("Open ▼ −£78.12"), StrategyLabWords.rowAmounts(stats, "GBP").map { it.text })
        val both = stats.copy(realisedToday = 12.5)
        assertEquals(listOf("Open ▼ −£78.12", "Closed today ▲ +£12.50"), StrategyLabWords.rowAmounts(both, "GBP").map { it.text })
        assertEquals("1 of 1 won", StrategyLabWords.record(stats))
        assertNull(StrategyLabWords.record(StrategyStats()))
        assertTrue(StrategyLabWords.rowAmounts(StrategyStats(), "GBP").isEmpty())
    }

    @Test fun eachSectionReadsInOneLine() {
        assertEquals("1% of equity per trade", StrategyLabWords.riskLine(1.0))
        assertEquals("0.5% of equity per trade", StrategyLabWords.riskLine(0.5))
        assertEquals("Stop 1.5× ATR · target 3R · hourly-trend exit on", StrategyLabWords.exitsLine(null, btc))
        assertEquals("Stop 20 pips · target 6R", StrategyLabWords.exitsLine(Strategy(stop = StopMode("pips", padAtr = null, pips = 20.0), tpR = 0.0), null))
        assertEquals("Any hour, every day", StrategyLabWords.hoursLine(Session(0, 0, List(7) { true })))
        assertEquals("07:00–16:00 broker time, Mon–Fri", StrategyLabWords.hoursLine(Session(420, 960)))
        assertEquals("1 trade at a time · waits 3 candles after a trade · no daily loss stop", StrategyLabWords.limitsLine(Strategy(), "GBP"))
    }

    @Test fun aRemovedBuiltInStrategyLeavesTheListAndIsOfferedBack() {
        val btc = LocalStrategies.Preset.BTC
        val hidden = setOf(btc.id)
        assertEquals(listOf("gold_breakout_h1"), StrategyLabWords.rows(emptyList(), hidden = hidden).map { it.id })
        assertEquals(listOf(btc), StrategyLabWords.removedPresets(hidden))
        assertEquals(2, StrategyLabWords.rows(emptyList(), hidden = emptySet()).size)
        assertTrue(StrategyLabWords.removedPresets(emptySet()).isEmpty())
    }

    @Test fun aRemovedBuiltInThatIsRunningIsStillShown() {
        val btc = LocalStrategies.Preset.BTC
        val running = LocalStrategies.set(com.golddesk.mobile.data.CoreSettings(), btc, "BTCUSD", true).strategies
        assertTrue(LocalStrategies.isOn(btc, running))
        val rows = StrategyLabWords.rows(running, hidden = setOf(btc.id))
        assertTrue(rows.toString(), rows.any { it.id == btc.id && it.on && it.preset == btc })
    }

    @Test fun removingABuiltInSaysItCanComeBackAndDeletingYourOwnDoesNot() {
        val builtIn = StrategyLabWords.rows(emptyList()).first()
        val mine = StrategyLabWords.Row("mine", "My breakout", listOf("XAUUSD"), "H1", false, null, null, null)
        val remove = StrategyLabWords.removeWords(builtIn)
        assertEquals("Remove…", remove.action)
        assertTrue(remove.body, "add it back" in remove.body && "changes you made to it are dropped" in remove.body)
        val delete = StrategyLabWords.removeWords(mine)
        assertEquals("Delete…", delete.action)
        assertTrue(delete.body, "add it back" !in delete.body)
    }

    @Test fun turningOnWarnsAboutRealMoneyAndTheMissingEdge() {
        val rows = StrategyLabWords.rows(emptyList())
        val gold = StrategyLabWords.turnOn(rows[1], armed = false)
        assertEquals("Gold H1 breakout on Auto?", gold.title)
        assertTrue(gold.lines.first().contains("real trades"))
        assertTrue(gold.lines.any { it.contains("disarmed") })
        assertTrue(gold.warning!!.startsWith("Unverified edge"))
        assertTrue(StrategyLabWords.turnOn(rows[0], armed = true).warning!!.startsWith("Unverified edge")) // BTC too since the 23 Nov replay
    }

    @Test fun theVerdictNeverClaimsMoreThanGrossPastCandles() {
        assertEquals("No trades in this history", StrategyLabWords.verdict(Backtest(bars = 1500, symbol = "XAUUSD", timeframe = "H1")).headline)
        assertEquals("Signals came, none were taken", StrategyLabWords.verdict(Backtest(signals = 4, blocked = mapOf("Cooldown" to 4))).headline)
        assertEquals("Too few trades to judge", StrategyLabWords.verdict(Backtest(trades = 8, wins = 6, totalR = 9.0)).headline)
        val lost = StrategyLabWords.verdict(Backtest(trades = 40, wins = 10, losses = 30, totalR = -12.0))
        assertEquals("Lost over this history", lost.headline)
        assertTrue(lost.detail.contains("−12.00R"))
        val made = StrategyLabWords.verdict(Backtest(trades = 40, wins = 20, losses = 20, totalR = 15.5))
        assertEquals(StrategyLabWords.Tone.OK, made.tone)
        assertTrue(made.detail.contains("not proof"))
        assertEquals("50%", StrategyLabWords.winRate(Backtest(trades = 40, wins = 20)))
        assertEquals("−4.20R", StrategyLabWords.worstRun(Backtest(maxDrawdownR = 4.2)))
    }

    @Test fun waitingForTheEngineIsSaidInPlainWords() {
        assertTrue(StrategyLabWords.engineWaiting(java.net.ConnectException("refused")).contains("still starting"))
        assertTrue(StrategyLabWords.engineWaiting(java.net.SocketTimeoutException()).contains("did not answer in time"))
        assertEquals("The engine is not ready yet (not armed). Trying again.",
            StrategyLabWords.engineWaiting(com.golddesk.mobile.data.CoreError(409, "not_armed", "")))
        assertTrue(StrategyLabWords.engineWaiting(IllegalStateException("x")).contains("Trying again"))
    }

    @Test fun aFailedBreakSaysWhereItAims() {
        val fb = com.golddesk.mobile.data.Entry(kind = "failed_break", periods = listOf("week"))
        assertEquals("target the other end of last week's range", StrategyLabWords.targetWords(0.0, null, fb))
        assertEquals("target the middle of yesterday's range", StrategyLabWords.targetWords(0.0, null, fb.copy(periods = listOf("day"), aim = "mid")))
        assertEquals("target the other end of the broken range", StrategyLabWords.targetWords(0.0, null, fb.copy(periods = listOf("day", "week"))))
        // its own target wins, and other entries read as before
        assertEquals("target 2R", StrategyLabWords.targetWords(0.0, com.golddesk.mobile.data.TargetMode("r_multiple", r = 2.0), fb))
        assertEquals("target 6R", StrategyLabWords.targetWords(0.0, null, com.golddesk.mobile.data.Entry()))
        val signal = com.golddesk.mobile.data.StopMode("last_swing", padAtr = 0.1)
        assertEquals("Stop beyond the failed high or low", StrategyLabWords.stopWords(signal, fb))
        assertEquals("Stop behind the signal candle", StrategyLabWords.stopWords(signal, com.golddesk.mobile.data.Entry()))
    }
}
