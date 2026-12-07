package com.golddesk.mobile

import com.golddesk.mobile.ui.serverDayStart
import org.junit.Assert.assertEquals
import org.junit.Test

class HistoryDayTest {
    // Vantage's server clock runs at UTC+3, so its day starts at 21:00 UTC.
    private val offset = 3 * 3600L

    @Test
    fun todayStartsAtTheServersMidnightNotUtcs() {
        val now = 1790191740L // 23 Sep 2026 19:29 UTC
        assertEquals(1790110800L, serverDayStart(now, offset)) // 22 Sep 21:00 UTC
    }

    @Test
    fun theAsiaOpenBelongsToTheNewServerDay() {
        // 22:01 UTC on the 22nd is 01:01 server time on the 23rd: MT5 counts it as today.
        val asiaOpen = 1790114460L
        assertEquals(serverDayStart(1790191740L, offset), serverDayStart(asiaOpen, offset))
    }
}
