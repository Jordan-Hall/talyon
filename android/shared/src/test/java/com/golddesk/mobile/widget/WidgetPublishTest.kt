package com.golddesk.mobile.widget

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WidgetPublishTest {
    @Test
    fun firstPublishIsDue() {
        assertTrue(WidgetData.due(0L, 1_000L))
    }

    @Test
    fun underThirtySecondsIsNotDue() {
        assertFalse(WidgetData.due(100_000L, 129_999L))
    }

    @Test
    fun exactlyThirtySecondsIsDue() {
        assertTrue(WidgetData.due(100_000L, 130_000L))
    }

    @Test
    fun afterThirtySecondsIsDue() {
        assertTrue(WidgetData.due(100_000L, 200_000L))
    }
}
