package com.golddesk.mobile.data

import com.golddesk.mobile.ui.StrategyLabWords
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HoursGridTest {
    private val weekdays = Session()

    @Test
    fun theOpensSitInTheirBlocks() {
        assertEquals(listOf("London" to 1, "New York" to 2), HoursGrid.OPENS.map { it.name to it.block })
        assertEquals("08:00", HoursGrid.OPENS[0].time)
        assertEquals("14:30", HoursGrid.OPENS[1].time)
        assertEquals(listOf("00–07", "07–12", "12–17", "17–20", "20–24"), HoursGrid.BLOCKS.map { it.label })
    }

    @Test
    fun anyHourShowsEveryBlockOnItsDays() {
        val m = HoursGrid.mask(weekdays)
        assertEquals(listOf(31, 31, 31, 31, 31, 0, 0), m)
    }

    @Test
    fun anOlderBrokerWindowShowsInUkBlocks() {
        // 09:00-19:00 on a broker clock two hours ahead of UTC is 07:00-17:00 UTC.
        val m = HoursGrid.mask(Session(9 * 60, 19 * 60), serverOffsetMinutes = 120)
        assertEquals(0b0_0110, m[0])
        assertEquals(0, m[5])
    }

    @Test
    fun paintingSavesAMaskAndClearsTheBrokerWindow() {
        val start = Session(9 * 60, 19 * 60)
        val painted = HoursGrid.set(start, HoursGrid.defaultMask(false), day = 0, block = 3, on = true)!!
        assertEquals(listOf(0b0_1110, 6, 6, 6, 6, 0, 0), painted.ukHours)
        assertEquals(0, painted.startMinute)
        assertEquals(0, painted.endMinute)
        assertEquals(listOf(true, true, true, true, true, false, false), painted.days)
        assertNull(HoursGrid.problem(painted))
    }

    @Test
    fun theLastBlockCannotBeSwitchedOff() {
        val one = HoursGrid.painted(weekdays, listOf(2, 0, 0, 0, 0, 0, 0))
        assertNull(HoursGrid.set(one, one.ukHours!!, 0, 1, on = false))
        assertEquals("Switch on at least one block of hours", HoursGrid.problem(one.copy(ukHours = List(7) { 0 })))
    }

    @Test
    fun theBuilderRefusesAnEmptyGrid() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "M15", "Gold").copy(session = weekdays.copy(ukHours = List(7) { 0 }))
        assertEquals("Switch on at least one block of hours", StrategyBuilder.problem(d))
    }

    @Test
    fun weekendRowsShowForMarketsThatTradeThem() {
        assertFalse(HoursGrid.showsWeekend(weekdays, marketTradesWeekends = false))
        assertTrue(HoursGrid.showsWeekend(weekdays, marketTradesWeekends = true))
        assertTrue(HoursGrid.showsWeekend(Session(days = List(7) { true }), false))
        assertEquals(listOf(6, 6, 6, 6, 6, 6, 6), HoursGrid.defaultMask(true))
        assertEquals(List(7) { 31 }, HoursGrid.everyHour(weekdays, true).ukHours)
    }

    @Test
    fun theLineSaysTheHoursInUkTime() {
        assertEquals("07:00–17:00 UK, Mon–Fri", HoursGrid.line(HoursGrid.defaultMask(false)))
        assertEquals("Every hour, every day", HoursGrid.line(List(7) { 31 }))
        assertEquals("00:00–07:00 and 17:00–20:00 UK, Mon", HoursGrid.line(listOf(0b0_1001, 0, 0, 0, 0, 0, 0)))
        assertEquals("Painted hours, UK time, Mon, Tue", HoursGrid.line(listOf(1, 2, 0, 0, 0, 0, 0)))
        assertEquals("07:00–17:00 UK, Mon–Fri", StrategyLabWords.hoursLine(HoursGrid.painted(weekdays, HoursGrid.defaultMask(false))))
        // Unpainted sessions keep their broker-time words.
        assertEquals("07:00–16:00 broker time, Mon–Fri", StrategyLabWords.hoursLine(Session(420, 960)))
    }

    @Test
    fun theGridTravelsAsUkHoursAndOlderSettingsStillRead() {
        val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; explicitNulls = false }
        val old = json.decodeFromString(Session.serializer(), """{"start_minute":420,"end_minute":960,"days":[true,true,true,true,true,false,false]}""")
        assertNull(old.ukHours)
        assertFalse(json.encodeToString(Session.serializer(), old).contains("uk_hours"))
        val painted = HoursGrid.painted(old, HoursGrid.defaultMask(false))
        val text = json.encodeToString(Session.serializer(), painted)
        assertTrue(text, text.contains("\"uk_hours\":[6,6,6,6,6,0,0]"))
        assertNotNull(json.decodeFromString(Session.serializer(), text).ukHours)
    }
}
