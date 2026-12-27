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

    @Test fun brokenModelTextIsNotShown() {
        assertFalse(EdgeAiEngine.isCoherentLmReply("al zero exit"))
    }
}
