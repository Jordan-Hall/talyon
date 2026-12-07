package com.golddesk.mobile.chart

import com.golddesk.mobile.data.Markup
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PeriodLevelsTest {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true }

    /** Markup as gd-core writes it, with previous and current day, week and month. */
    private val markup = json.decodeFromString(Markup.serializer(), """
        {"symbol":"XAUUSD","timeframe":"M15","atr":2.0,"periods":[
          {"period":"day","current":false,"start":1,"end":2,"high":2410.5,"low":2390.0,"mid":2400.25,"high_taken":true,"low_taken":false},
          {"period":"day","current":true,"start":2,"end":3,"high":2415.0,"low":2401.0,"mid":2408.0,"high_taken":false,"low_taken":false},
          {"period":"week","current":false,"start":0,"end":2,"high":2450.0,"low":2350.0,"mid":2400.0,"high_taken":false,"low_taken":true},
          {"period":"week","current":true,"start":2,"end":3,"high":2415.0,"low":2390.0,"mid":2402.5,"high_taken":false,"low_taken":false},
          {"period":"month","current":false,"start":0,"end":2,"high":2500.0,"low":2300.0,"mid":2400.0,"high_taken":false,"low_taken":false}
        ]}
    """.trimIndent())

    @Test fun periodsParseFromTheEnginesMarkup() {
        assertEquals(5, markup.periods.size)
        val pd = markup.periods.first()
        assertEquals("day", pd.period)
        assertFalse(pd.current)
        assertEquals(2410.5, pd.high, 0.0)
        assertTrue(pd.highTaken)
        assertFalse(pd.lowTaken)
        assertEquals("an older engine sends none", 0, json.decodeFromString(Markup.serializer(), """{"symbol":"X"}""").periods.size)
    }

    @Test fun theDefaultsArePreviousDayWeekAndMonthAndNeverTheRunningPeriod() {
        val lines = PeriodLevels.lines(markup.periods, LevelChoice())
        assertEquals(listOf("PDH", "PDL", "PDM", "PWH", "PWL", "PWM", "PMH", "PML", "PMM"), lines.map { it.label })
        assertTrue("CDH, CWH… are never drawn", lines.none { it.price == 2415.0 })
    }

    @Test fun eachSwitchAddsOrRemovesItsLines() {
        assertEquals(listOf("PMH", "PML", "PMM"), PeriodLevels.lines(markup.periods, LevelChoice(day = false, week = false, month = true)).map { it.label })
        assertTrue(PeriodLevels.lines(markup.periods, LevelChoice(day = false, week = false, month = false)).isEmpty())
        assertEquals(listOf("PDH", "PDL"), PeriodLevels.lines(markup.periods, LevelChoice(week = false, month = false, mids = false)).map { it.label })
    }

    @Test fun midsAreDashedAndTakenExtremesDimmer() {
        val lines = PeriodLevels.lines(markup.periods, LevelChoice()).associateBy { it.label }
        assertTrue(lines.getValue("PDM").mid)
        assertFalse(lines.getValue("PDH").mid)
        assertTrue("traded through since", lines.getValue("PDH").taken)
        assertFalse(lines.getValue("PDL").taken)
        assertTrue(lines.getValue("PWL").taken)
        assertFalse("a mid is never taken", lines.getValue("PWM").taken)
    }

    @Test fun labelsFollowTheChosenStyleOrTheOwnersOwnName() {
        val words = LevelChoice(labels = LabelStyle.WORDS, week = false, month = false)
        assertEquals(listOf("Prev day high", "Prev day low", "Prev day 50%"), PeriodLevels.lines(markup.periods, words).map { it.label })
        val own = LevelChoice(dayName = "Yesterday", week = false, month = false)
        assertEquals(listOf("Yesterday high", "Yesterday low", "Yesterday 50%"), PeriodLevels.lines(markup.periods, own).map { it.label })
        assertTrue(PeriodLevels.lines(markup.periods, LevelChoice(labels = LabelStyle.NONE)).all { it.label.isEmpty() })
    }

    @Test fun coloursAreDistinctByDefaultAndTheOwnersWhenSet() {
        val d = LevelChoice()
        assertEquals(3, setOf(PeriodLevels.colorOf("day", d), PeriodLevels.colorOf("week", d), PeriodLevels.colorOf("month", d)).size)
        assertEquals(androidx.compose.ui.graphics.Color(0xFF22C55E), PeriodLevels.colorOf("week", d.copy(weekColour = 0xFF22C55E)))
    }
}
