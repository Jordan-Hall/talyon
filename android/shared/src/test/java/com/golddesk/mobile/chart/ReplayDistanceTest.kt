package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Test

class ReplayDistanceTest {
    @Test fun `a currency pair's small moves are not rounded away`() {
        assertEquals(5, ReplayLearning.distanceDecimals(1.0684))
        assertEquals(3, ReplayLearning.distanceDecimals(156.2))
        assertEquals(2, ReplayLearning.distanceDecimals(4300.0))
    }
}
