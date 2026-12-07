package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DivergenceMarksTest {
    @Test
    fun bearishAndBullishReportsMapToTheirBarIndexAndSide() {
        val reply = """{"ok":true,"divergences":[""" +
            """{"index":4,"kind":"bear","price":15,"delta":20,"against":"delta"},""" +
            """{"index":9,"kind":"bull","price":5,"delta":-20,"against":"cvd"}]}"""
        assertEquals(listOf(DivergenceMark(4, bullish = false), DivergenceMark(9, bullish = true)), DivergenceMarks.parse(reply))
    }

    @Test
    fun anUnknownKindIsIgnored() {
        val reply = """{"ok":true,"divergences":[{"index":2,"kind":"hidden","price":1,"delta":1,"against":"delta"}]}"""
        assertTrue(DivergenceMarks.parse(reply).isEmpty())
    }

    @Test
    fun emptyAndMalformedRepliesGiveNoMarks() {
        assertTrue(DivergenceMarks.parse(null).isEmpty())
        assertTrue(DivergenceMarks.parse("").isEmpty())
        assertTrue(DivergenceMarks.parse("not json").isEmpty())
        assertTrue(DivergenceMarks.parse("""{"ok":false,"error":"x"}""").isEmpty())
        assertTrue(DivergenceMarks.parse("""{"ok":true,"divergences":[]}""").isEmpty())
    }
}
