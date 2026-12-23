package com.golddesk.mobile.ui

import com.golddesk.mobile.chart.PositionTool
import org.junit.Assert.assertEquals
import org.junit.Test

class ReviewStepTest {
    private val tool = PositionTool.of(
        com.golddesk.mobile.chart.TradeReview(symbol = "XAUUSD", isBuy = true, openTime = 600, closeTime = 1_200, entry = 100.0, exit = 101.0,
            stop = 99.0, targets = listOf(102.0), marks = listOf(com.golddesk.mobile.chart.TradeMark(com.golddesk.mobile.chart.MarkKind.EXIT, 1_200, 101.0, 0.01)), net = 5.0),
        LongArray(40) { it * 60L }, 40, 60, 2)!!

    @Test fun eachStepLandsOnItself() {
        assertEquals(ReviewStep.entries, ReviewStep.of(tool, 40))
        for (step in ReviewStep.of(tool, 40)) assertEquals(step, ReviewStep.at(step.cursor(tool, 40), tool))
    }

    @Test fun nothingAfterATradeThatClosedOnTheLastCandle() {
        assertEquals(listOf(ReviewStep.BEFORE, ReviewStep.ENTRY, ReviewStep.EXIT), ReviewStep.of(tool, tool.exitIndex!! + 1))
    }

    @Test fun heldIsShort() {
        assertEquals("35m", heldFor(0, 35 * 60))
        assertEquals("6h 3m", heldFor(0, 6 * 3600 + 180))
        assertEquals("", heldFor(5, 5))
    }
}
