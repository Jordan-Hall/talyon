package com.golddesk.mobile.orderflow.sources

import org.junit.Assert.assertEquals
import org.junit.Test
import java.time.LocalDate

class GoldRollTest {
    private fun d(s: String) = LocalDate.parse(s)

    @Test fun firstNoticeAndLastTradingDaysFollowTheComexRules() {
        val z26 = GoldContract(GoldRoot.GC, 2026, 12)
        assertEquals(d("2026-11-30"), z26.firstNoticeDay) // Monday
        assertEquals(d("2026-12-29"), z26.lastTradingDay) // third last business day of December
        assertEquals(d("2026-09-30"), GoldContract(GoldRoot.GC, 2026, 10).firstNoticeDay)
        // 31 January 2027 is a Sunday, so the last business day is Friday the 29th.
        assertEquals(d("2027-01-29"), GoldContract(GoldRoot.GC, 2027, 2).firstNoticeDay)
    }

    @Test fun symbolsInEachForm() {
        val z26 = GoldContract(GoldRoot.GC, 2026, 12)
        assertEquals("GCZ6", z26.engineSymbol)
        assertEquals("/GCZ26:XCEC", z26.dxFeedSymbol)
        val g27 = GoldContract(GoldRoot.MGC, 2027, 2)
        assertEquals("MGCG7", g27.engineSymbol)
        assertEquals("/MGCG27:XCEC", g27.dxFeedSymbol)
        assertEquals("December 2026 (GCZ6)", z26.words)
    }

    @Test fun todayIsDecember2026() {
        assertEquals(GoldContract(GoldRoot.GC, 2026, 12), GoldRoll.active(GoldRoot.GC, d("2026-10-03")))
        assertEquals(GoldContract(GoldRoot.MGC, 2026, 12), GoldRoll.active(GoldRoot.MGC, d("2026-10-03")))
    }

    @Test fun rollsFiveBusinessDaysBeforeFirstNoticeDay() {
        val z26 = GoldContract(GoldRoot.GC, 2026, 12)
        assertEquals(d("2026-11-23"), GoldRoll.rollDate(z26))
        assertEquals(z26, GoldRoll.active(GoldRoot.GC, d("2026-11-20"))) // Friday before: still December
        assertEquals(z26, GoldRoll.active(GoldRoot.GC, d("2026-11-22"))) // Sunday: still December
        assertEquals(GoldContract(GoldRoot.GC, 2027, 2), GoldRoll.active(GoldRoot.GC, d("2026-11-23")))
        // October rolled on 23 September.
        assertEquals(GoldContract(GoldRoot.GC, 2026, 10), GoldRoll.active(GoldRoot.GC, d("2026-09-22")))
        assertEquals(z26, GoldRoll.active(GoldRoot.GC, d("2026-09-23")))
        // February 2027 rolls on Friday 22 January.
        assertEquals(d("2027-01-22"), GoldRoll.rollDate(GoldContract(GoldRoot.GC, 2027, 2)))
        assertEquals(GoldContract(GoldRoot.GC, 2027, 4), GoldRoll.active(GoldRoot.GC, d("2027-01-22")))
    }

    @Test fun oddMonthsAreSkippedAndYearsWrap() {
        // In an odd month the next even one is used.
        assertEquals(GoldContract(GoldRoot.GC, 2027, 4), GoldRoll.active(GoldRoot.GC, d("2027-03-01")))
        assertEquals(GoldContract(GoldRoot.GC, 2027, 2), GoldRoll.next(GoldContract(GoldRoot.GC, 2026, 12)))
        assertEquals(GoldContract(GoldRoot.GC, 2026, 12), GoldRoll.next(GoldContract(GoldRoot.GC, 2026, 10)))
    }

    @Test fun businessDayCountingSkipsWeekends() {
        assertEquals(d("2026-11-27"), GoldRoll.businessDaysBefore(d("2026-11-30"), 1))
        assertEquals(d("2026-11-30"), GoldRoll.businessDaysBefore(d("2026-11-30"), 0))
    }
}
