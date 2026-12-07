package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class RuleLineFormatterTest {

    @Test
    fun joinsNonBlankLinesWithMiddleDot() {
        val out = RuleLineFormatter.compactSummary(
            listOf(" 50% at TP1 ", "", "Stop to breakeven after TP1", "Rest trails")
        )
        assertEquals("50% at TP1 · Stop to breakeven after TP1 · Rest trails", out)
    }

    @Test
    fun fallsBackWhenEmpty() {
        assertEquals("Default trading rules", RuleLineFormatter.compactSummary(listOf(" ", "")))
    }
}
