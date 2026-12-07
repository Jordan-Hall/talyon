package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class DictationTextTest {
    @Test fun anEmptyBoxTakesWhatWasSaid() {
        assertEquals("Never risk more than 1% a trade", DictationText.join("", " Never risk more than 1% a trade "))
    }

    @Test fun spokenWordsStartANewSentenceAfterTypedOnes() {
        assertEquals("No trades on Friday. Stop after two losses", DictationText.join("No trades on Friday", "Stop after two losses"))
        assertEquals("No trades on Friday. Stop after two losses", DictationText.join("No trades on Friday.  ", "Stop after two losses"))
        assertEquals("Is that all? Stop after two losses", DictationText.join("Is that all?", "Stop after two losses"))
    }

    @Test fun nothingHeardLeavesTheBoxAsItWas() {
        assertEquals("No trades on Friday", DictationText.join("No trades on Friday", "  "))
    }

    @Test fun theBoxLimitHolds() {
        assertEquals("abc. d", DictationText.join("abc", "defgh", max = 6))
        assertEquals("ab", DictationText.join("abc", "", max = 2))
    }
}
