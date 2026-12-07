package com.golddesk.mobile.ui

import com.golddesk.mobile.chart.MarkKind
import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.BacktestTrade
import kotlinx.serialization.json.Json
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.GroupBacktest
import com.golddesk.mobile.data.Robustness
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.Sweep
import com.golddesk.mobile.data.SweepAxis
import com.golddesk.mobile.data.SweepChoice
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class BacktestDepthWordsTest {
    // The same settings as CoreClient's reader, so the tests decode as the phone does.
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    private val original = Strategy(id = "bos", name = "Break and retest")
    private val london = Strategy(id = "bos-london", name = "Break and retest · London", splitFrom = "bos")
    private val overlap = Strategy(id = "bos-overlap", name = "Break and retest · London and New York", splitFrom = "bos")
    private val all = listOf(original, london, overlap, Strategy(id = "other", name = "Other"))

    @Test fun aGroupBacktestDecodes() {
        val raw = """{
            "combined": {"id": "bos-london+bos-overlap", "symbol": "XAUUSD", "timeframe": "M15", "trades": 3, "total_r": 2.5,
                "sample": [{"time": 100, "side": "buy", "entry": 2031.2, "exit": 2043.6, "r": 2.0, "outcome": "target", "strategy": "bos-london"}],
                "trades_listed_all": true, "data_quality": "m1"},
            "parts": [{"id": "bos-london", "trades": 2, "total_r": 3.0}, {"id": "bos-overlap", "trades": 1, "total_r": -0.5}],
            "max_positions": 2, "peak_open": 2
        }"""
        val g = json.decodeFromString(GroupBacktest.serializer(), raw)
        assertEquals(2, g.parts.size)
        assertEquals("bos-london", g.combined.sample.single().strategy)
        assertTrue(g.combined.tradesListedAll)
        assertEquals("At most 2 trades open at once across the copies (limit 2).", BacktestDepthWords.peakLine(g))
        assertEquals("At most 1 trade open at once across the copies (limit 1).", BacktestDepthWords.peakLine(g.copy(peakOpen = 1, maxPositions = 1)))
        assertEquals("London: 2 trades, ▲ +3.00R", BacktestDepthWords.partLine(g.parts[0], all))
        assertEquals("London and New York: 1 trade, ▼ −0.50R", BacktestDepthWords.partLine(g.parts[1], all))
        assertEquals("gone: 0 trades, 0.00R", BacktestDepthWords.partLine(Backtest(id = "gone"), all))
        assertEquals("▲ Buy · London", BacktestDepthWords.tradeTitle(g.combined.sample.single(), all))
        assertEquals("▼ Sell", BacktestDepthWords.tradeTitle(BacktestTrade(side = "sell"), all))
    }

    @Test fun aBacktestWithRobustnessDecodes() {
        val raw = """{
            "trades": 40, "sample": [], "trades_listed_all": true,
            "robustness": {
                "trades": 40, "holdout_from": 1767225600,
                "evidence": {"anything": [1, 2, 3], "nested": {"x": 1}},
                "passes_gate": false, "gate_reason": "Too few trades in the held-out part.",
                "trials": 1, "deflated_sharpe": 0.62,
                "monte_carlo": {"samples": 1000, "trades": 40, "median_max_drawdown": 310.5, "p95_max_drawdown": 620.0,
                    "worst_max_drawdown": 900.0, "probability_of_ruin": 0.0, "median_final_equity": 10500.0},
                "start_balance": 10000.0,
                "words": ["The last 30% of the trades made +3.0R.", "Plan for a drop of 620 (6%)."]
            }
        }"""
        val b = json.decodeFromString(Backtest.serializer(), raw)
        val r = b.robustness!!
        assertEquals(40, r.trades)
        assertEquals(1_767_225_600L, r.holdoutFrom)
        assertEquals(0.62, r.deflatedSharpe!!, 1e-9)
        assertEquals(620.0, r.monteCarlo.p95MaxDrawdown, 0.0)
        assertEquals(2, r.words.size)
        assertEquals("Too few trades in the held-out part.", BacktestDepthWords.gateLine(r))
        assertEquals("Would pass the quality check", BacktestDepthWords.gateLine(r.copy(passesGate = true)))
        assertEquals("Would not pass the quality check", BacktestDepthWords.gateLine(Robustness(gateReason = " ")))
        // an older engine sends neither
        val old = json.decodeFromString(Backtest.serializer(), "{}")
        assertNull(old.robustness)
        assertFalse(old.tradesListedAll)
    }

    @Test fun theBadgeWords() {
        assertEquals("Real ticks", BacktestWords.quality(Backtest(dataQuality = "ticks")))
        assertEquals("M1 path", BacktestWords.quality(Backtest(dataQuality = "m1")))
        assertEquals("Bars only", BacktestWords.quality(Backtest(dataQuality = "bars")))
        assertEquals("Bars only", BacktestWords.quality(Backtest(dataQuality = "something new")))
        assertEquals("No tick files for these days, so the exits were read minute by minute.",
            BacktestDepthWords.dataNote(Backtest(dataQuality = "m1", dataNote = "No tick files for these days, so the exits were read minute by minute.")))
        assertNull(BacktestDepthWords.dataNote(Backtest()))
    }

    @Test fun theCsvNoteFollowsTheList() {
        val one = listOf(BacktestTrade())
        assertEquals("The export holds the first 1 of the 3 trades.", BacktestWords.csvNote(Backtest(trades = 3, sample = one)))
        assertNull(BacktestWords.csvNote(Backtest(trades = 3, sample = one, tradesListedAll = true)))
        assertNull(BacktestWords.csvNote(Backtest(trades = 1, sample = one)))
    }

    @Test fun aSweepDecodesAndItsGridIndexesRowByRow() {
        val raw = """{
            "x": {"key": "target_r", "values": [1.0, 2.0, 3.0]}, "x_label": "Target (R)",
            "y": {"key": "stop_atr", "values": [1.5, 2.0]}, "y_label": "Stop (× ATR)",
            "cells": [
                {"x": 1.0, "y": 1.5, "trades": 10, "total_r": 1.0, "profit_factor": 1.2, "win_rate": 0.5, "max_drawdown_r": 2.0},
                {"x": 2.0, "y": 1.5, "trades": 10, "total_r": -2.0, "profit_factor": 0.8, "win_rate": 0.4, "max_drawdown_r": 3.0, "sharpe": -0.1},
                {"x": 3.0, "y": 1.5, "invalid": "This strategy has no moving averages.", "trades": 0, "total_r": 0.0, "profit_factor": 0.0, "win_rate": 0.0, "max_drawdown_r": 0.0},
                {"x": 1.0, "y": 2.0, "trades": 9, "total_r": 0.0, "profit_factor": 1.0, "win_rate": 0.5, "max_drawdown_r": 1.0},
                {"x": 2.0, "y": 2.0, "trades": 9, "total_r": 6.4, "profit_factor": 2.0, "win_rate": 0.6, "max_drawdown_r": 1.5, "sharpe": 0.4},
                {"x": 3.0, "y": 2.0, "trades": 8, "total_r": 4.0, "profit_factor": 1.8, "win_rate": 0.4, "max_drawdown_r": 2.5}
            ],
            "best": 4, "pbo": 0.35, "deflated_sharpe": 0.7,
            "symbol": "XAUUSD", "timeframe": "M15", "from": 1, "to": 2, "data_quality": "m1",
            "words": ["The best pair could be luck: 35% chance."]
        }"""
        val s = json.decodeFromString(Sweep.serializer(), raw)
        assertEquals(6, s.cells.size)
        assertEquals(0.35, s.pbo!!, 1e-9)
        // row is the y (down) value, column the x (across) value
        assertEquals(2.0, BacktestDepthWords.cellAt(s, 1, 1)!!.y, 0.0)
        assertEquals(2.0, BacktestDepthWords.cellAt(s, 1, 1)!!.x, 0.0)
        assertEquals(3.0, BacktestDepthWords.cellAt(s, 0, 2)!!.x, 0.0)
        assertEquals(1.5, BacktestDepthWords.cellAt(s, 0, 2)!!.y, 0.0)
        assertNull(BacktestDepthWords.cellAt(s, 2, 0))
        assertNull(BacktestDepthWords.cellAt(s, 0, 3))
        assertNull(BacktestDepthWords.cellAt(s, -1, 0))
        assertTrue(BacktestDepthWords.isBest(s, 1, 1))
        assertFalse(BacktestDepthWords.isBest(s, 0, 1))
        assertEquals("–", BacktestDepthWords.cellText(BacktestDepthWords.cellAt(s, 0, 2)))
        assertEquals("–", BacktestDepthWords.cellText(null))
        assertEquals("+6.4", BacktestDepthWords.cellText(BacktestDepthWords.cellAt(s, 1, 1)))
        assertEquals("−2.0", BacktestDepthWords.cellText(BacktestDepthWords.cellAt(s, 0, 1)))
        assertEquals("0.0", BacktestDepthWords.cellText(BacktestDepthWords.cellAt(s, 1, 0)))
        assertEquals("Best: Stop (× ATR) 2, Target (R) 2, +6.4R over 9 trades.", BacktestDepthWords.bestLine(s))
        assertNull(BacktestDepthWords.bestLine(s.copy(best = null)))
        assertEquals("1.5", BacktestDepthWords.axisValue(1.5))
        assertEquals("2", BacktestDepthWords.axisValue(2.0))
    }

    @Test fun theSweepPicksTwoDifferentSettingsOfAtMostSixValues() {
        val choices = listOf(
            SweepChoice("stop_atr", "Stop (× ATR)", listOf(1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0)),
            SweepChoice("target_r", "Target (R)", listOf(1.0, 2.0)),
        )
        assertEquals(0 to 1, BacktestDepthWords.defaultPair(choices))
        assertNull(BacktestDepthWords.defaultPair(choices.take(1)))
        assertEquals(SweepAxis("stop_atr", listOf(1.0, 1.5, 2.0, 2.5, 3.0, 3.5)), BacktestDepthWords.axis(choices[0]))
        assertTrue(BacktestDepthWords.pairOk(choices[0], choices[1]))
        assertFalse(BacktestDepthWords.pairOk(choices[0], choices[0]))
        assertFalse(BacktestDepthWords.pairOk(choices[0], null))
        val body = json.encodeToString(com.golddesk.mobile.data.SweepRequest.serializer(),
            com.golddesk.mobile.data.SweepRequest(original, "XAUUSD", 1500, BacktestDepthWords.axis(choices[0]), BacktestDepthWords.axis(choices[1])))
        val obj = json.parseToJsonElement(body) as kotlinx.serialization.json.JsonObject
        assertEquals(setOf("strategy", "symbol", "bars", "x", "y", "start_balance", "compounding"), obj.keys)
    }

    @Test fun splitBySessionIsOfferedOnceAndCopiesSitUnderTheirOriginal() {
        assertTrue(BacktestDepthWords.canSplit(Strategy(id = "solo"), builtIn = false, all = all))
        assertFalse("already has copies", BacktestDepthWords.canSplit(original, builtIn = false, all = all))
        assertFalse("a copy", BacktestDepthWords.canSplit(london, builtIn = false, all = all))
        assertFalse("built in", BacktestDepthWords.canSplit(Strategy(id = "solo"), builtIn = true, all = all))
        assertFalse(BacktestDepthWords.canSplit(null, builtIn = false, all = all))
        assertTrue(BacktestDepthWords.hasGroup(original, all))
        assertTrue(BacktestDepthWords.hasGroup(london, all))
        assertFalse(BacktestDepthWords.hasGroup(all[3], all))

        assertEquals("London", BacktestDepthWords.sessionLabel(london))
        assertEquals("New York", BacktestDepthWords.sessionLabel(Strategy(id = "a-b-new-york", splitFrom = "a-b")))
        assertEquals("Asia", BacktestDepthWords.sessionLabel(Strategy(id = "bos-asia", splitFrom = "bos")))
        assertEquals("Copy of Break and retest for London and New York", BacktestDepthWords.copyLine(overlap, all))
        assertNull(BacktestDepthWords.copyLine(original, all))
        assertEquals("A copy for London. The strategy it was split from has been deleted.", BacktestDepthWords.copyLine(london, listOf(london)))

        // saved order: a copy first, the original later, an orphan copy, another strategy
        val orphan = Strategy(id = "gone-asia", splitFrom = "gone")
        val saved = listOf(overlap, Strategy(id = "first"), original, orphan, london)
        val grouped = BacktestDepthWords.grouped(saved, { it.id }, { it.splitFrom }).map { it.first.id to it.second }
        assertEquals(listOf("first" to false, "bos" to false, "bos-overlap" to true, "bos-london" to true, "gone-asia" to false), grouped)
    }

    @Test fun anEngineRefusalShowsAsItCame() {
        val refused = CoreError(400, "invalid", "Turn off Break first: its session copies trade the same hours.")
        assertEquals("Turn off Break first: its session copies trade the same hours.", BacktestDepthWords.plainRefusal(refused).message)
        val other = CoreError(409, "lease_held_by", "held by desk")
        assertSame(other, BacktestDepthWords.plainRefusal(other))
    }

    @Test fun aTestedTradeOnTheChart() {
        val t = BacktestTrade(time = 1_000, side = "buy", entry = 2031.2, exit = 2043.6, r = 2.0, outcome = "target",
            entryTime = 1_900, exitTime = 5_000, lots = 0.1, stop = 2025.0, target = 2043.6, profit = 124.0)
        assertEquals("Entry 2031.20, stop 2025.00, target 2043.60, exit 2043.60 (target), +2.0 R", BacktestDepthWords.tradeWords(t, 2))
        assertEquals("Entry 2031, exit 2025 (moved stop), −1.0 R",
            BacktestDepthWords.tradeWords(t.copy(stop = 0.0, target = 0.0, exit = 2025.0, r = -1.0, outcome = "managed_stop"), 0))
        assertEquals("closed by its rule", BacktestDepthWords.outcomeWord("closed_by_rule"))
        assertEquals("something new", BacktestDepthWords.outcomeWord("something_new"))

        assertEquals(1_900L to 5_000L, BacktestDepthWords.tradeTimes(t))
        // an older engine sends no fill or close time: the signal candle stands in
        assertEquals(1_000L to 1_000L, BacktestDepthWords.tradeTimes(t.copy(entryTime = 0, exitTime = 0)))

        val review = BacktestDepthWords.tradeReview(t, "XAUUSD")
        assertEquals("XAUUSD", review.symbol)
        assertTrue(review.isBuy)
        assertEquals(1_900L, review.openTime)
        assertEquals(5_000L, review.closeTime)
        assertEquals(2025.0, review.stop!!, 0.0)
        assertEquals(listOf(2043.6), review.targets)
        assertEquals(listOf(MarkKind.SIGNAL, MarkKind.ENTRY, MarkKind.EXIT), review.marks.map { it.kind })
        val bare = BacktestDepthWords.tradeReview(t.copy(stop = 0.0, target = 0.0, outcome = "open", lots = 0.0), "XAUUSD")
        assertNull(bare.stop)
        assertTrue(bare.targets.isEmpty())
        assertNull(bare.exit)
        assertNull(bare.net)

        assertEquals("M15", BacktestDepthWords.reviewTimeframe("M15"))
        assertNull(BacktestDepthWords.reviewTimeframe("H4"))

        // the list: newest first, a page at a time
        val b = Backtest(sample = (1..120).map { BacktestTrade(time = it.toLong()) })
        val first = BacktestDepthWords.tradesShown(b, BacktestDepthWords.TRADES_PAGE)
        assertEquals(50, first.size)
        assertEquals(120L, first.first().time)
        assertEquals(120, BacktestDepthWords.tradesShown(b, 150).size)
    }
}
