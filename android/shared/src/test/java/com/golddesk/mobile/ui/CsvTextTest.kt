package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class CsvTextTest {
    @Test fun `text with commas or quotes stays in one cell`() {
        assertEquals("Manual", csvText("Manual"))
        assertEquals("\"Gold, fast\"", csvText("Gold, fast"))
        assertEquals("\"The \"\"one\"\"\"", csvText("The \"one\""))
    }
}
