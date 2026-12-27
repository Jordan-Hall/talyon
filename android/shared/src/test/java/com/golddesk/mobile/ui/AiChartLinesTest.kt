package com.golddesk.mobile.ui

import com.golddesk.mobile.engine.EdgeAiEngine
import com.golddesk.mobile.engine.EdgeAiEngine.ChartAction
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AiChartLinesTest {
    private val draw = listOf(ChartAction.ClearAiDrawings, ChartAction.DrawHLine("ai-entry", 49_610.0, "AI Entry", "#D9A441"))

    @Test fun wholeWordsDecideWhatWasAsked() {
        val expected = mapOf(
            "Can we draw a line where you think I should go into on the trade?" to "draw_entry",
            "Where should I buy gold?" to "draw_entry",
            "Plot my entry" to "draw_entry",
            "Is there a clear entry on the chart?" to "draw_entry",
            "How is the market looking?" to "why_signal",
            "Why wait right now?" to "why_signal",
            "What lot size fits my margin?" to "sizing_risk",
            "Mark support and resistance zones" to "support_resistance",
            "Clear AI lines" to "clear_drawings",
            "Clear the chart" to "clear_drawings",
        )
        for ((asked, intent) in expected) assertEquals(asked, intent, EdgeAiEngine.classifyPromptIntent(asked))
    }

    @Test fun drawingAgainNeverReusesTheIdBeingDeleted() {
        val first = planAiLines(emptyList(), "BTCUSD", draw, 1_000L)
        val again = planAiLines(first.added, "BTCUSD", draw, 1_000L)
        assertEquals(first.added, again.removed)
        assertTrue(again.added.map { it.id }.intersect(first.added.map { it.id }.toSet()).isEmpty())
        assertTrue(again.added.all { it.id.startsWith("ai-entry-") && it.keepPrivate })
    }

    @Test fun anotherMarketDoesNotTakeTheLine() {
        val btc = planAiLines(emptyList(), "BTCUSD", draw, 1_000L).added.single()
        val gold = planAiLines(emptyList(), "XAUUSD", draw, 1_000L).added.single()
        assertFalse(btc.id == gold.id)
    }

    private fun candles(n: Int, lastOpen: Long) =
        (0 until n).map { EdgeAiEngine.BarInput(lastOpen - (n - 1 - it) * 900L, 1.0, 1.1, 0.9, 1.0, 5.0) }

    @Test fun theCandleStillBeingDrawnIsNotGivenToTheModels() {
        assertEquals(69, EdgeAiEngine.closedBars(candles(70, 900_000L), "M15", 900_020L).size)
        assertEquals(70, EdgeAiEngine.closedBars(candles(70, 900_000L), "M15", 900_900L).size)
    }

    @Test fun oldCandlesStopATradeCall() {
        assertEquals(null, EdgeAiEngine.oldPrices(candles(70, 900_000L), "M15", 900_600L))
        assertTrue(EdgeAiEngine.oldPrices(candles(70, 900_000L), "M15", 986_400L) != null)
    }

    @Test fun aVerySmallPriceKeepsItsFigures() {
        assertEquals("0.00001234", EdgeAiEngine.fmtLevel(0.00001234))
        assertEquals("157.123", EdgeAiEngine.fmtLevel(157.123))
    }
}
