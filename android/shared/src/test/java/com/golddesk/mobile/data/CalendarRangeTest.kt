package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Test
import java.time.LocalDate

class CalendarRangeTest {
    private val sun6Dec = LocalDate.of(2026, 12, 6)

    @Test
    fun aWeekRunsMondayToSundayAroundTheChosenDay() {
        val week = CalendarRange.days(CalendarSpan.Week, sun6Dec)
        assertEquals(LocalDate.of(2026, 11, 30), week.first())
        assertEquals(sun6Dec, week.last())
        assertEquals(7, week.size)
    }

    @Test
    fun theMonthGridIsMondayFirstAndPadded() {
        val grid = CalendarRange.monthGrid(sun6Dec)
        // 1 Dec 2026 is a Tuesday: one empty cell, then the 1st.
        assertEquals(null, grid[0][0])
        assertEquals(LocalDate.of(2026, 12, 1), grid[0][1])
        assertEquals(31, grid.flatten().filterNotNull().size)
        grid.forEach { assertEquals(7, it.size) }
    }

    @Test
    fun eventsLandOnTheirUtcDayAndStepsMoveBySpan() {
        val late = CalendarReading(name = "late", timestamp = LocalDate.of(2026, 12, 4).toEpochDay() * 86400.0 + 86399)
        assertEquals(LocalDate.of(2026, 12, 4), CalendarRange.dayOf(late))
        assertEquals(listOf(late), CalendarRange.byDay(listOf(late))[LocalDate.of(2026, 12, 4)])
        assertEquals(LocalDate.of(2027, 1, 6), CalendarRange.step(CalendarSpan.Month, sun6Dec, 1))
        assertEquals(LocalDate.of(2026, 11, 29), CalendarRange.step(CalendarSpan.Week, sun6Dec, -1))
    }
}
