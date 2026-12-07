package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.DayClose
import com.golddesk.mobile.data.TodayState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class EquityLineTest {
    private val day = 86_400_000L
    private val todayStart = 20_000 * day
    private val now = todayStart + day / 2

    @Test fun `without an earlier day today fills the width`() {
        val l = EquityLine.layout(TodayState(startEquity = 300.0, equity = listOf(300.0, 290.0, 280.0)), now)
        assertEquals(0f, l.todayFrom)
        assertEquals(listOf(0f, 0.5f, 1f), l.points.map { it.x })
        assertNull(l.firstDayMs)
    }

    @Test fun `earlier days by date, then today across its own share`() {
        val t = TodayState(startEquity = 300.0, equity = listOf(300.0, 280.0, 260.0),
            days = listOf(DayClose(todayStart - 3 * day, 320.0), DayClose(todayStart - day, 300.0), DayClose(todayStart - 2 * day, 310.0)))
        val l = EquityLine.layout(t, now)
        val from = 1f - EquityLine.TODAY_WIDTH
        assertEquals(from, l.todayFrom)
        assertEquals(todayStart - 3 * day, l.firstDayMs)
        // Oldest close at the left, yesterday's close where today begins, oldest first.
        assertEquals(listOf(320.0, 310.0, 300.0, 300.0, 280.0, 260.0), l.points.map { it.value })
        assertEquals(0f, l.points[0].x, 1e-6f)
        assertEquals(from / 2, l.points[1].x, 1e-6f)
        assertEquals(from, l.points[2].x, 1e-6f)
        assertEquals(1f, l.points.last().x, 1e-6f)
    }

    @Test fun `today only fills the width even with earlier days`() {
        val t = TodayState(startEquity = 300.0, equity = listOf(300.0, 280.0, 260.0),
            days = listOf(DayClose(todayStart - 3 * day, 320.0), DayClose(todayStart - day, 300.0)))
        val l = EquityLine.layout(t, now, todayOnly = true)
        assertEquals(0f, l.todayFrom)
        assertNull(l.firstDayMs)
        assertEquals(listOf(300.0, 280.0, 260.0), l.points.map { it.value })
        assertEquals(listOf(0f, 0.5f, 1f), l.points.map { it.x })
        assertEquals(true, EquityLine.hasEarlierDays(t, now))
        assertEquals(false, EquityLine.hasEarlierDays(TodayState(equity = listOf(1.0)), now))
    }

    @Test fun `the corner change runs from the oldest close`() {
        val s = CoreState(equity = 257.5, today = TodayState(days = listOf(DayClose(todayStart - day, 300.0), DayClose(todayStart - 5 * day, 250.0))))
        assertEquals(7.5 to (todayStart - 5 * day), HomeWords.sinceChange(s))
        assertNull(HomeWords.sinceChange(CoreState(equity = 257.5, today = TodayState())))
    }

    @Test fun `the start label is the day and month`() {
        val nov2026 = java.time.LocalDate.of(2026, 11, 22).toEpochDay() * day
        assertEquals("17 Oct", EquityLine.dayLabel(java.time.LocalDate.of(2026, 10, 17).toEpochDay() * day, nov2026))
        // A year back the year is written, so "since 23 Nov" is not mistaken for this month.
        assertEquals("23 Nov 2025", EquityLine.dayLabel(java.time.LocalDate.of(2025, 11, 23).toEpochDay() * day, nov2026))
    }

    @Test fun `a finger reads the nearest point, with its time`() {
        val t = TodayState(startEquity = 300.0, equity = listOf(300.0, 0.0, 280.0, 260.0),
            equityMs = listOf(todayStart + 60_000, todayStart + 120_000, todayStart + 180_000, now))
        val l = EquityLine.layout(t, now, todayOnly = true)
        // The blank sample is dropped and the times stay with their values.
        assertEquals(listOf(todayStart + 60_000, todayStart + 180_000, now), l.points.map { it.atMs })
        assertEquals(280.0, EquityLine.nearest(l, 0.45f)!!.value, 1e-9)
        assertEquals(300.0, EquityLine.nearest(l, -2f)!!.value, 1e-9)
        assertEquals(260.0, EquityLine.nearest(l, 7f)!!.value, 1e-9)
        assertNull(EquityLine.nearest(EquityLine.Layout(emptyList(), 0f, null), 0.5f))
        assertEquals("12:00", EquityLine.whenLabel(l.points.last(), java.time.ZoneOffset.UTC))
        assertEquals(-40.0, EquityLine.changeAt(l, l.points.last(), 300.0)!!, 1e-9)
    }

    @Test fun `no times from an older desk reads no time`() {
        val t = TodayState(startEquity = 300.0, equity = listOf(300.0, 280.0, 260.0), equityMs = listOf(1L))
        val l = EquityLine.layout(t, now, todayOnly = true)
        assertEquals(listOf<Long?>(null, null, null), l.points.map { it.atMs })
        assertEquals("", EquityLine.whenLabel(l.points[1]))
    }

    @Test fun `an earlier day reads its close and the change from the close before`() {
        val t = TodayState(startEquity = 300.0, equity = listOf(300.0, 280.0, 260.0),
            days = listOf(DayClose(todayStart - 2 * day, 320.0), DayClose(todayStart - day, 300.0)))
        val l = EquityLine.layout(t, now)
        val first = l.points[0]; val second = l.points[1]
        assertEquals("Close " + EquityLine.dayLabel(todayStart - day), EquityLine.whenLabel(second))
        assertNull(EquityLine.changeAt(l, first, 300.0))
        assertEquals(-20.0, EquityLine.changeAt(l, second, 300.0)!!, 1e-9)
    }
}
