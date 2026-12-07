package com.golddesk.mobile.data

import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.temporal.TemporalAdjusters

/** Day, week or month: how much of the calendar one screen shows. */
enum class CalendarSpan { Day, Week, Month }

/**
 * The calendar's date arithmetic, kept out of the screen so it can be tested:
 * which days a span covers, which events fall on a day, and how a month lays
 * out on a Monday-first grid. All in UTC, as the release times are shown.
 */
object CalendarRange {
    fun dayOf(e: CalendarReading): LocalDate =
        Instant.ofEpochMilli((e.timestamp * 1000).toLong()).atZone(ZoneOffset.UTC).toLocalDate()

    fun today(nowMs: Long = System.currentTimeMillis()): LocalDate =
        Instant.ofEpochMilli(nowMs).atZone(ZoneOffset.UTC).toLocalDate()

    /** The days [span] shows around [anchor]: one day, Monday to Sunday, or the calendar month. */
    fun days(span: CalendarSpan, anchor: LocalDate): List<LocalDate> {
        val (from, to) = when (span) {
            CalendarSpan.Day -> anchor to anchor
            CalendarSpan.Week -> anchor.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY)).let { it to it.plusDays(6) }
            CalendarSpan.Month -> anchor.withDayOfMonth(1) to anchor.with(TemporalAdjusters.lastDayOfMonth())
        }
        return generateSequence(from) { it.plusDays(1) }.takeWhile { !it.isAfter(to) }.toList()
    }

    /** The month as rows of seven (Monday first); null pads the days outside it. */
    fun monthGrid(anchor: LocalDate): List<List<LocalDate?>> {
        val days = days(CalendarSpan.Month, anchor)
        val lead = days.first().dayOfWeek.value - 1
        val cells: List<LocalDate?> = List(lead) { null } + days
        return cells.chunked(7).map { row -> row + List(7 - row.size) { null } }
    }

    /** One step back or forward by the span. */
    fun step(span: CalendarSpan, anchor: LocalDate, by: Long): LocalDate = when (span) {
        CalendarSpan.Day -> anchor.plusDays(by)
        CalendarSpan.Week -> anchor.plusWeeks(by)
        CalendarSpan.Month -> anchor.plusMonths(by)
    }

    /** The events on each day, in release order. */
    fun byDay(events: List<CalendarReading>): Map<LocalDate, List<CalendarReading>> =
        events.sortedBy { it.timestamp }.groupBy(::dayOf)
}
