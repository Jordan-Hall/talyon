package com.golddesk.mobile.chart

import androidx.compose.ui.graphics.Color
import com.golddesk.mobile.data.PeriodLevel
import java.time.LocalDateTime
import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StudySettingsTest {
    // ---- the settings model -------------------------------------------------

    @Test fun nothingIsOnAndEverythingIsStandardUntilChanged() {
        val s = StudySettings()
        assertFalse(s.orb.enabled)
        assertFalse(s.oltg.enabled)
        assertTrue(s.looks.isEmpty())
        assertEquals(BandMode.TWO, s.vwap.bands)
        assertEquals(ZoneOpacity.NORMAL, s.zones.opacity)
        assertEquals(StudySettings(), StudySettings.decode(""))
    }

    @Test fun everySettingSurvivesBeingSavedAndRead() {
        val s = StudySettings(
            orb = OrbSettings(enabled = true, zone = "America/New_York", startHour = 9, startMinute = 30, minutes = 15, extendMinutes = 90, showHigh = true, showLow = false, showMid = false, colour = 0xFF22C55E),
            zones = ZoneSettings(ZoneOpacity.STRONG, 0xFF14B8A6, null, 0xFFEC4899, 0xFF94A3B8),
            vwap = VwapSettings(BandMode.ONE),
            looks = mapOf("ema:21" to LineLook(0xFFEF4444, 2.4f), "vwap:7" to LineLook(null, 3.2f)),
            oltg = OltgSettings(enabled = true, dailyHigh = 0xFF123456, showLabels = false, labelSize = LabelSize.LARGE, orbMinutes = 45, londonHour = 4, orbZone = "Europe/London",
                showEma100 = false, ema200Width = 5, vwapColour = 0xFF654321, fvgLength = 20, fvgMax = 10, fvgTransparency = 70, bearMidColour = 0xFF111111),
        )
        assertEquals(s, StudySettings.decode(s.encode()))
    }

    @Test fun anUnreadableStoredStringFallsBackToStandardInsteadOfCrashing() {
        assertEquals(StudySettings(), StudySettings.decode("not;a=real;;=string%%"))
        val odd = StudySettings.decode(Kv.encode(mapOf("orb" to Kv.encode(mapOf("h" to "99", "len" to "-4", "zone" to "")))))
        assertEquals(23, odd.orb.startHour)
        assertEquals(1, odd.orb.minutes)
        assertEquals("Europe/London", odd.orb.zone)
    }

    @Test fun resetGoesBackToStandardButKeepsTheSwitch() {
        assertEquals(OrbSettings(enabled = true), OrbSettings(enabled = true, zone = "Asia/Tokyo", minutes = 5, colour = 1L).reset())
        assertEquals(OltgSettings(enabled = true), OltgSettings(enabled = true, dailyHigh = 5L, showEma50 = false).reset())
        assertEquals(ZoneSettings(), ZoneSettings(ZoneOpacity.LIGHT, 1L).reset())
    }

    @Test fun aLineBackToStandardLeavesNothingStored() {
        val s = StudySettings().withLook("ema:50", LineLook(0xFF000000, null)).withLook("sma:200", LineLook(null, 2.4f))
        assertEquals(2, s.looks.size)
        assertEquals(1, s.withLook("ema:50", LineLook()).looks.size)
        assertTrue(s.withoutLooks("ema", "sma").looks.isEmpty())
        assertEquals(1, s.withLook("vwap:1", LineLook(1L)).withoutLooks("ema", "sma").looks.size)
    }

    @Test fun anIndicatorsOwnColourAndThicknessReachTheChart() {
        val model = ChartModel(900)
        val ema = Indicator(Indicator.EMA, 21)
        assertEquals(ema.color, model.colorOf(ema))
        assertEquals(1.6f, model.widthOf(ema, 1.6f), 0f)
        model.studies = model.studies.withLook(ema.id, LineLook(0xFF22C55E, 3.2f))
        assertEquals(Color(0xFF22C55E), model.colorOf(ema))
        assertEquals(3.2f, model.widthOf(ema, 1.6f), 0f)
    }

    @Test fun vwapBandsFollowTheChoice() {
        assertTrue(BandMode.OFF.multiples().isEmpty())
        assertEquals(listOf(1.0, -1.0), BandMode.ONE.multiples())
        assertEquals(listOf(2.0, 1.0, -1.0, -2.0), BandMode.TWO.multiples())
    }

    @Test fun theChartComputesWhatTheOltgStudyDrawsOnlyWhileItIsOn() {
        assertTrue(OltgSettings().neededIndicators().isEmpty())
        val on = OltgSettings(enabled = true, showEma100 = false)
        assertEquals(listOf("ema:50", "ema:200", "vwap:1"), on.neededIndicators().map { it.id })
        val model = ChartModel(900)
        model.indicators = listOf(Indicator(Indicator.EMA, 200))
        model.studies = StudySettings(oltg = on)
        assertEquals(listOf("ema:200", "ema:50", "vwap:1"), model.studyIndicators().map { it.id })
    }

    // ---- the day, week and month sheets --------------------------------------

    private fun lvl(period: String, hi: Double, lo: Double) = PeriodLevel(period = period, high = hi, low = lo, mid = (hi + lo) / 2)
    private val periods = listOf(lvl("day", 20.0, 10.0), lvl("week", 30.0, 5.0), lvl("month", 40.0, 1.0))

    @Test fun eachPeriodHidesItsOwnHighLowOrMiddle() {
        val choice = LevelChoice().withLook("day", PeriodLook(high = false)).withLook("week", PeriodLook(low = false, mid = false)).withLook("month", PeriodLook(mid = false))
        assertEquals(listOf("PDL", "PDM", "PWH", "PMH", "PML"), PeriodLevels.lines(periods, choice).map { it.label })
    }

    @Test fun aPeriodsMiddleFollowsTheGeneralChoiceUntilItHasItsOwn() {
        val general = LevelChoice(mids = false)
        assertEquals(listOf("PDH", "PDL", "PWH", "PWL", "PMH", "PML"), PeriodLevels.lines(periods, general).map { it.label })
        val own = general.withLook("week", PeriodLook(mid = true))
        assertEquals(listOf("PDH", "PDL", "PWH", "PWL", "PWM", "PMH", "PML"), PeriodLevels.lines(periods, own).map { it.label })
    }

    @Test fun lineStyleIsPerPeriodAndTheMiddleStaysApart() {
        val choice = LevelChoice().withLook("day", PeriodLook(style = LineStyle.DOTTED)).withLook("week", PeriodLook(style = LineStyle.DASHED))
        val lines = PeriodLevels.lines(periods, choice).associateBy { it.label }
        assertEquals(LineStyle.DOTTED, lines.getValue("PDH").style)
        assertEquals(LineStyle.DASHED, lines.getValue("PDM").style)
        assertEquals(LineStyle.DASHED, lines.getValue("PWL").style)
        assertEquals("a dashed high needs a different middle", LineStyle.DOTTED, lines.getValue("PWM").style)
        assertEquals(LineStyle.SOLID, lines.getValue("PMH").style)
    }

    @Test fun periodLooksAndColoursSaveAndResetOnePeriodOnly() {
        val look = PeriodLook(false, true, true, LineStyle.DASHED)
        val set = LevelChoice().withLook("day", look).withColour("day", 0xFF22C55E).withName("day", "Yesterday").withColour("week", 0xFFEF4444)
        assertEquals(look, PeriodLook.decode(set.dayLook.encode()))
        assertNull(PeriodLook.decode(PeriodLook(mid = null).encode()).mid)
        val reset = set.resetPeriod("day")
        assertEquals(PeriodLook(), reset.dayLook)
        assertNull(reset.dayColour)
        assertEquals("", reset.dayName)
        assertEquals(0xFFEF4444, reset.weekColour)
        assertTrue("on or off is not part of the look", reset.day)
    }

    @Test fun theOldChoicesLookTheSameAsBefore() {
        assertEquals(listOf("PDH", "PDL", "PDM", "PWH", "PWL", "PWM", "PMH", "PML", "PMM"), PeriodLevels.lines(periods, LevelChoice()).map { it.label })
        assertEquals(LineStyle.DASHED, PeriodLevels.lines(periods, LevelChoice()).first { it.mid }.style)
    }

    // ---- opening range -------------------------------------------------------------

    private fun epoch(zone: String, y: Int, mo: Int, d: Int, h: Int, mi: Int): Long = LocalDateTime.of(y, mo, d, h, mi).atZone(ZoneId.of(zone)).toEpochSecond()

    private fun bars(vararg t: Triple<Long, Double, Double>): Triple<LongArray, DoubleArray, DoubleArray> =
        Triple(LongArray(t.size) { t[it].first }, DoubleArray(t.size) { t[it].second }, DoubleArray(t.size) { t[it].third })

    @Test fun theLondonRangeIsTheHighestHighAndLowestLowOfItsFirstMinutes() {
        val z = "Europe/London"
        val (t, h, l) = bars(
            Triple(epoch(z, 2026, 11, 16, 7, 45), 99.0, 90.0),
            Triple(epoch(z, 2026, 11, 16, 8, 0), 105.0, 100.0),
            Triple(epoch(z, 2026, 11, 16, 8, 15), 110.0, 101.0),
            Triple(epoch(z, 2026, 11, 16, 8, 30), 150.0, 50.0),
        )
        val r = Orb.ranges(t, h, l, 4, OrbSettings(enabled = true).spec())
        assertEquals(1, r.size)
        assertEquals(110.0, r[0].high, 0.0)
        assertEquals(100.0, r[0].low, 0.0)
        assertEquals(105.0, r[0].mid, 0.0)
        assertEquals(epoch(z, 2026, 11, 16, 8, 0), r[0].start)
        assertEquals(r[0].start + 30 * 60, r[0].end)
    }

    @Test fun theStartFollowsThePlacesDaylightSaving() {
        val ny = OrbSettings(enabled = true, zone = "America/New_York", startHour = 9, startMinute = 30, minutes = 15).spec()
        // 9:30 in New York is 13:30 UTC in summer and 14:30 UTC in winter.
        for (open in listOf(epoch("UTC", 2026, 7, 1, 13, 30), epoch("UTC", 2026, 12, 1, 14, 30))) {
            val r = Orb.ranges(longArrayOf(open - 900, open), doubleArrayOf(9.0, 5.0), doubleArrayOf(8.0, 4.0), 2, ny)
            assertEquals("only the 9:30 candle", 5.0, r.single().high, 0.0)
        }
        // 13:30 UTC in December is 8:30 in New York: not inside the range
        assertTrue(Orb.ranges(longArrayOf(epoch("UTC", 2026, 12, 1, 13, 30)), doubleArrayOf(9.0), doubleArrayOf(8.0), 1, ny).isEmpty())
    }

    @Test fun aRangeCanRunPastMidnightAndEachDayHasItsOwn() {
        val z = "America/New_York"
        val spec = OltgSettings(enabled = true, orbMinutes = 120).orbSpecs().first()
        assertEquals("Asia", spec.name)
        val (t, h, l) = bars(
            Triple(epoch(z, 2026, 11, 16, 20, 0), 10.0, 5.0),
            Triple(epoch(z, 2026, 11, 16, 23, 45), 99.0, 1.0),
            Triple(epoch(z, 2026, 11, 16, 21, 45), 12.0, 4.0),
            Triple(epoch(z, 2026, 11, 17, 20, 15), 20.0, 15.0),
        )
        val r = Orb.ranges(t, h, l, 4, spec).sortedBy { it.start }
        assertEquals(2, r.size)
        assertEquals(12.0, r[0].high, 0.0); assertEquals(4.0, r[0].low, 0.0)
        assertEquals(20.0, r[1].high, 0.0)
        val overMidnight = OrbSettings(enabled = true, zone = z, startHour = 23, startMinute = 0, minutes = 120).spec()
        val (t2, h2, l2) = bars(Triple(epoch(z, 2026, 11, 17, 0, 30), 7.0, 6.0))
        assertEquals("a candle after midnight belongs to the evening's range", 7.0, Orb.ranges(t2, h2, l2, 1, overMidnight).single().high, 0.0)
    }

    @Test fun anUnknownZoneDrawsNothingInsteadOfFailing() {
        val spec = OrbSettings(enabled = true, zone = "Mars/Olympus").spec()
        assertTrue(Orb.ranges(longArrayOf(1L), doubleArrayOf(1.0), doubleArrayOf(1.0), 1, spec).isEmpty())
        assertFalse(OrbSettings(zone = "Mars/Olympus").validZone)
        assertTrue(OrbSettings(zone = "Europe/Paris").validZone)
    }

    @Test fun aDayWithoutACandleInsideItsRangeGetsNoBox() {
        val z = "Europe/London"
        val spec = OrbSettings(enabled = true, minutes = 5).spec()
        val (t, h, l) = bars(Triple(epoch(z, 2026, 11, 16, 8, 15), 5.0, 4.0))
        assertTrue(Orb.ranges(t, h, l, 1, spec).isEmpty())
        assertEquals(900L, Orb.longestTimeframe(15))
    }

    // ---- OLTG ---------------------------------------------------------------------------

    @Test fun theOltgLevelsAreThePagesLinesWithItsColoursAndNoWeeklyMiddle() {
        val o = OltgSettings(enabled = true)
        val lines = OltgLevels.lines(periods + lvl("day", 99.0, 98.0).copy(current = true), o)
        assertEquals(listOf("Daily High", "Daily Low", "Daily 50%", "Weekly High", "Weekly Low", "Monthly High", "Monthly Low", "Monthly 50%"), lines.map { it.label })
        assertTrue("the running day is never drawn", lines.none { it.price == 99.0 })
        val by = lines.associateBy { it.label }
        assertEquals(Color(0xFFFF9800), by.getValue("Daily High").colour)
        assertEquals(Color(0xFFFDD835), by.getValue("Daily 50%").colour)
        assertEquals(Color(0xFFF23645), by.getValue("Weekly Low").colour)
        assertEquals(Color(0xFF787B86), by.getValue("Monthly 50%").colour)
        assertEquals(15.0, by.getValue("Daily 50%").price, 0.0)
    }

    @Test fun oltgLabelsCanBeTurnedOffAndItsColoursChanged() {
        val lines = OltgLevels.lines(periods, OltgSettings(enabled = true, showLabels = false, weeklyHigh = 0xFF000001))
        assertTrue(lines.all { it.label.isEmpty() })
        assertEquals(Color(0xFF000001), lines[3].colour)
    }

    @Test fun oltgLabelSizesScaleTheText() {
        assertEquals(listOf(0.8f, 1f, 1.2f, 1.5f), LabelSize.values().map { it.scale })
        assertEquals(LabelSize.SMALL, OltgSettings().labelSize)
    }

    /** Rows are high, low, close. */
    private fun gapBars(rows: List<DoubleArray>) = Triple(DoubleArray(rows.size) { rows[it][0] }, DoubleArray(rows.size) { rows[it][1] }, DoubleArray(rows.size) { rows[it][2] })

    private val up = listOf(
        doubleArrayOf(10.0, 9.0, 9.5), doubleArrayOf(14.0, 9.5, 13.5), doubleArrayOf(16.0, 12.0, 15.0),
        doubleArrayOf(17.0, 14.0, 16.0), doubleArrayOf(18.0, 15.0, 17.0),
    )

    @Test fun aGapIsTheThirdCandlesLowAboveTheFirstsHigh() {
        val (h, l, c) = gapBars(up)
        val g = OltgFvg.gaps(h, l, c, 5, OltgSettings(enabled = true)).single()
        assertTrue(g.bullish)
        assertEquals(10.0, g.lo, 0.0); assertEquals(12.0, g.hi, 0.0)
        assertEquals(1, g.from)
        assertEquals(4, g.to)
    }

    @Test fun aCandleClosingBeyondTheGapRemovesItWhenRemovalIsOn() {
        val closing = up.toMutableList().also { it[3] = doubleArrayOf(17.0, 8.0, 9.0) }
        val (h, l, c) = gapBars(closing)
        assertTrue(OltgFvg.gaps(h, l, c, 5, OltgSettings(enabled = true)).none { it.lo == 10.0 && it.hi == 12.0 })
        assertEquals(1, OltgFvg.gaps(h, l, c, 5, OltgSettings(enabled = true, fvgRemoveOnClose = false)).count { it.lo == 10.0 && it.hi == 12.0 })
    }

    @Test fun gapSwitchesLengthAndLimitAreHonoured() {
        val o = OltgSettings(enabled = true)
        val (h, l, c) = gapBars(up)
        assertTrue(OltgFvg.gaps(h, l, c, 5, o.copy(showBullFvg = false)).isEmpty())
        assertTrue(OltgFvg.gaps(h, l, c, 5, o.copy(showFvg = false)).isEmpty())
        val long = gapBars(up + List(10) { doubleArrayOf(18.0, 15.0, 17.0) })
        assertEquals("the box is the length asked for", 4, OltgFvg.gaps(long.first, long.second, long.third, 15, o.copy(fvgLength = 3)).single().to)
        assertEquals(13, OltgFvg.gaps(long.first, long.second, long.third, 15, o).single().to)
        val many = gapBars(List(40) { i -> doubleArrayOf(10.0 + i * 10 + 5, 10.0 + i * 10, 10.0 + i * 10 + 4) })
        assertEquals(2, OltgFvg.gaps(many.first, many.second, many.third, 40, o.copy(fvgMax = 2)).size)
    }

    @Test fun aBearishGapIsTheThirdCandlesHighBelowTheFirstsLow() {
        val down = listOf(doubleArrayOf(20.0, 18.0, 19.0), doubleArrayOf(18.5, 12.0, 12.5), doubleArrayOf(14.0, 10.0, 11.0))
        val (h, l, c) = gapBars(down)
        val g = OltgFvg.gaps(h, l, c, 3, OltgSettings(enabled = true)).single()
        assertFalse(g.bullish)
        assertEquals(14.0, g.lo, 0.0); assertEquals(18.0, g.hi, 0.0)
        assertTrue(OltgFvg.gaps(h, l, c, 3, OltgSettings(enabled = true, showBearFvg = false)).isEmpty())
    }

    @Test fun theStudyRowsAndLegendsOpenTheRightSheet() {
        assertEquals(StudyKeys.EMA, StudyKeys.of(Indicator(Indicator.EMA, 21)))
        assertEquals(StudyKeys.EMA, StudyKeys.of(Indicator(Indicator.SMA, 200)))
        assertEquals(StudyKeys.VWAP, StudyKeys.of(Indicator(Indicator.VWAP, 7)))
        assertEquals(listOf("ORB", "Zones", "EMAs", "VWAP", "Monthly", "Weekly", "Daily", "OLTG levels"), StudyKeys.ALL.map { it.second })
    }
}
