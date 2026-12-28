package com.golddesk.mobile.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WholeWordsTest {
    @Test fun `a line may end between words and never inside one`() {
        assertTrue(splitsAWord("Obsidian", listOf(7)))
        assertTrue(splitsAWord("Stop limit", listOf(8)))
        assertFalse(splitsAWord("Stop limit", listOf(5)))
        assertFalse(splitsAWord("Stop limit", listOf(4)))
        assertFalse(splitsAWord("Lots", emptyList()))
    }
}
