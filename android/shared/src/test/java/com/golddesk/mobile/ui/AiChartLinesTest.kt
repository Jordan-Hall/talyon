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
            "What's the price?" to "price",
            "Why is the price dropping?" to "why_signal",
            "What's the trend?" to "trend",
            "Is bitcoin going up or down" to "trend",
            "How is my trade doing?" to "my_trades",
            "Should I buy now" to "why_signal",
            "How's bitcoin doing?" to "why_signal",
            // What a microphone makes of an empty room.
            "" to "unclear", "you" to "unclear", "Thank you." to "unclear", "um" to "unclear", "Okay" to "unclear",
        )
        for ((asked, intent) in expected) assertEquals(asked, intent, EdgeAiEngine.classifyPromptIntent(asked))
    }

    @Test fun wordsThatAskNothingNeverGetATradeAnswer() {
        for (said in listOf("", "you", "Thank you.")) {
            val (intent, words) = EdgeAiEngine.plainAnswer("BTCUSD", "M15", candles(70, 900_000L), said, 900_600L)!!
            assertEquals("unclear", intent)
            assertFalse(EdgeAiEngine.isTradeCall(intent))
            for (call in listOf("WAIT", "BUY", "SELL", "break above")) assertFalse("$said: $words", call in words)
        }
    }

    @Test fun differentQuestionsNeverGetTheSameReply() {
        val asked = listOf("hello", "tell me a joke", "what's the price", "what's the trend", "how is my trade doing")
        val replies = asked.map { EdgeAiEngine.plainAnswer("BTCUSD", "M15", candles(70, 900_000L), it, 900_600L)!!.second }
        assertEquals(replies.size, replies.toSet().size)
    }

    @Test fun priceAndTrendAreAnsweredAndSayWhenPricesAreOld() {
        val bars = (0 until 70).map { EdgeAiEngine.BarInput(900_000L - (69 - it) * 900L, 100.0 + it, 101.5 + it, 99.5 + it, 101.0 + it, 5.0) }
        val now = EdgeAiEngine.plainAnswer("BTCUSD", "M15", bars, "what's the price", 900_600L)!!.second
        assertTrue(now, "170.000" in now && "old" !in now)
        val trend = EdgeAiEngine.plainAnswer("BTCUSD", "M15", bars, "what's the trend", 986_400L)!!.second
        assertTrue(trend, "is up" in trend && "above" in trend && "old" in trend)
        assertEquals(null, EdgeAiEngine.plainAnswer("BTCUSD", "M15", bars, "should I buy now", 900_600L))
        // The badge's own age wins: a daily candle is still forming twelve hours after the last price.
        val daily = EdgeAiEngine.plainAnswer("BTCUSD", "D1", bars, "what's the price", 900_600L, priceAgeSec = 43_300L)!!.second
        assertTrue(daily, "12h old" in daily)
        // From the candles alone: the last one finished at 900,900.
        val finished = EdgeAiEngine.plainAnswer("BTCUSD", "M15", bars, "what's the price", 900_900L + 43_300L)!!.second
        assertTrue(finished, "12h old" in finished)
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
