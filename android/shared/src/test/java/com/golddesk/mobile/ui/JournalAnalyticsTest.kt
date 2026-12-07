package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Calendar
import java.util.TimeZone

class JournalAnalyticsTest {

    private fun makeRow(
        id: Long,
        symbol: String,
        net: Double,
        openUtcMs: Long,
        closeUtcMs: Long = openUtcMs + 3600_000L,
    ): LedgerRow {
        val t = Trade(
            positionId = id,
            symbol = symbol,
            side = "buy",
            openTime = openUtcMs / 1000L,
            closeTime = closeUtcMs / 1000L,
            entry = 2500.0,
            exit = 2510.0,
            volume = 0.10,
            profit = net,
            swap = 0.0,
            commission = 0.0,
            deals = emptyList(),
        )
        return LedgerRow(LedgerRow.Kind.ACCOUNT, t, null)
    }

    private fun utcMs(year: Int, month: Int, day: Int, hour: Int): Long =
        Calendar.getInstance(TimeZone.getTimeZone("UTC")).apply {
            set(year, month, day, hour, 0, 0)
            set(Calendar.MILLISECOND, 0)
        }.timeInMillis

    @Test
    fun summarizeComputesProfitFactorDrawdownAndStreaks() {
        val rows = listOf(
            makeRow(1, "XAUUSD", 200.0, utcMs(2026, Calendar.NOVEMBER, 2, 9)),
            makeRow(2, "XAUUSD", 150.0, utcMs(2026, Calendar.NOVEMBER, 2, 14)),
            makeRow(3, "EURUSD", -100.0, utcMs(2026, Calendar.NOVEMBER, 3, 14)),
            makeRow(4, "EURUSD", -50.0, utcMs(2026, Calendar.NOVEMBER, 4, 15)),
            makeRow(5, "XAUUSD", 300.0, utcMs(2026, Calendar.NOVEMBER, 5, 10)),
        )
        val s = JournalAnalytics.summarize(rows)
        assertEquals(5, s.trades)
        assertEquals(3, s.wins)
        assertEquals(2, s.losses)
        assertEquals(500.0, s.netPnl, 1e-6)
        assertEquals(650.0 / 150.0, s.profitFactor, 1e-6)
        assertEquals(60.0, s.winRatePct, 1e-6)
        assertEquals(150.0, s.maxDrawdown, 1e-6)
        assertEquals(2, s.maxWinStreak)
        assertEquals(2, s.maxLossStreak)
        assertEquals(1, s.currentStreak)
    }

    @Test
    fun sessionAndCalendarGroupingMatchesUtcHours() {
        val rows = listOf(
            makeRow(1, "XAUUSD", 120.0, utcMs(2026, Calendar.NOVEMBER, 2, 3)),  // Asia
            makeRow(2, "XAUUSD", 240.0, utcMs(2026, Calendar.NOVEMBER, 2, 14)), // Overlap only: each trade has one session
            makeRow(3, "GBPUSD", -60.0, utcMs(2026, Calendar.NOVEMBER, 3, 19)), // NY
        )
        val sessions = JournalAnalytics.bySession(rows).associateBy { it.key }
        assertEquals(1, sessions["asia"]?.trades)
        assertEquals(120.0, sessions["asia"]?.netPnl ?: 0.0, 1e-6)
        assertEquals(1, sessions["overlap"]?.trades)
        assertEquals(1, sessions["ny"]?.trades)
        assertEquals(-60.0, sessions["ny"]?.netPnl ?: 0.0, 1e-6)
        assertEquals(null, sessions["london"]?.trades?.takeIf { it > 0 })

        val days = JournalAnalytics.byDay(rows)
        val nov2 = days[Triple(2026, Calendar.NOVEMBER, 2)]
        assertTrue(nov2 != null)
        assertEquals(2, nov2!!.trades)
        assertEquals(360.0, nov2.netPnl, 1e-6)
    }
}
