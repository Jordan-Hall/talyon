package com.golddesk.mobile.widget

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Calendar
import java.util.Locale
import java.util.TimeZone

class TradingCoachWidgetTest {
    private val uk = TimeZone.getTimeZone("Europe/London")

    private fun ukTime(year: Int, monthZeroBased: Int, day: Int, hour: Int, minute: Int): Long =
        Calendar.getInstance(uk, Locale.UK).apply {
            set(year, monthZeroBased, day, hour, minute, 0)
            set(Calendar.MILLISECOND, 0)
        }.timeInMillis

    @Test
    fun detectsAllTradingSessionsAndWeekendAccurately() {
        // Wednesday 2026-11-25 (GMT)
        val asia = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 25, 4, 30), uk)
        assertEquals("Asian Session", asia.name)
        assertEquals("London in 3h 30m", asia.nextEvent)
        assertFalse(asia.isHighLiquidity)

        val london = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 25, 9, 15), uk)
        assertEquals("London Session", london.name)
        assertEquals("NY overlap in 3h 45m", london.nextEvent)
        assertTrue(london.isHighLiquidity)

        val overlap = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 25, 14, 0), uk)
        assertEquals("London / NY Overlap", overlap.name)
        assertEquals("LDN/NY", overlap.shortBadge)
        assertEquals("Overlap ends in 3h", overlap.nextEvent)
        assertTrue(overlap.isHighLiquidity)

        val ny = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 25, 18, 30), uk)
        assertEquals("New York Session", ny.name)
        assertEquals("Rollover in 2h 30m", ny.nextEvent)

        val rollover = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 25, 22, 15), uk)
        assertEquals("Rollover / Late NY", rollover.name)
        assertTrue(rollover.isRollover)

        // Saturday 2026-11-28
        val weekend = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 28, 12, 0), uk)
        assertEquals("Weekend Closed", weekend.name)
        assertTrue(weekend.isWeekend)
    }

    @Test
    fun contextualDisciplineCheckPrioritisesHighestRiskFirst() {
        val overlap = TradingCoachModel.sessionAt(ukTime(2026, Calendar.NOVEMBER, 25, 14, 0), uk)

        val hit = TradingCoachModel.check(WidgetSnapshot(lossUsed = 100.0, lossLimit = 100.0, lossStreak = 3), overlap)
        assertEquals(StatusTone.ALARM, hit.tone)
        assertTrue(hit.headline.contains("Daily loss limit"))

        val noStop = TradingCoachModel.check(
            WidgetSnapshot(rows = listOf(WidgetRow(symbol = "XAUUSD", buy = true, lots = 0.01, noStop = true))),
            overlap,
        )
        assertEquals(StatusTone.WARN, noStop.tone)
        assertTrue(noStop.headline.contains("without a stop"))

        val streak = TradingCoachModel.check(WidgetSnapshot(lossStreak = 2), overlap)
        assertEquals(StatusTone.WARN, streak.tone)
        assertTrue(streak.headline.contains("2 losses in a row"))

        val nearLimit = TradingCoachModel.check(WidgetSnapshot(lossUsed = 75.0, lossLimit = 100.0), overlap)
        assertEquals(StatusTone.WARN, nearLimit.tone)
        assertTrue(nearLimit.headline.contains("75%"))
    }

    @Test
    fun coachingTipsFilterCycleAndRespectComplianceCopyRules() {
        val forbidden = listOf("recommend", "institutional", "sniper", "proven")
        assertTrue(TradingCoachModel.TIPS.size >= 15)
        for (tip in TradingCoachModel.TIPS) {
            val allText = "${tip.title} ${tip.body} ${tip.actionLabel}".lowercase(Locale.UK)
            for (word in forbidden) {
                assertFalse("Tip '${tip.id}' contained forbidden word '$word'", allText.contains(word))
            }
        }
        val playbooks = TradingCoachModel.tipsFor(CoachingTopic.PLAYBOOKS)
        assertTrue(playbooks.size >= 4)
        assertEquals(playbooks[0], TradingCoachModel.tipAt(CoachingTopic.PLAYBOOKS, 0))
        assertEquals(playbooks[0], TradingCoachModel.tipAt(CoachingTopic.PLAYBOOKS, playbooks.size))
        assertEquals(playbooks.last(), TradingCoachModel.tipAt(CoachingTopic.PLAYBOOKS, -1))
    }

    @Test
    fun coachConfigRoundTripsAndWidgetPrivacyAndStylesWork() {
        val cfg = CoachWidgetConfig(CoachingTopic.RISK, showSession = true, showChecklist = false, showTip = true)
        assertEquals(cfg, CoachWidgetConfig.parse(cfg.encode()))
        assertEquals(CoachWidgetConfig(), CoachWidgetConfig.parse(null))

        assertEquals("••••", WidgetWords.masked(true, "10,240.50"))
        assertEquals("10,240.50", WidgetWords.masked(false, "10,240.50"))

        val amoled = WidgetTheme.colours(false, WidgetTheme.accentByKey("sky"), "amoled")
        assertEquals(0xFF000000L, amoled.background)
        assertEquals(0xFF4C92F2L, amoled.accent)
        val slate = WidgetTheme.colours(false, WidgetTheme.GOLD, "slate")
        assertEquals(0xFF1A2432L, slate.surface)

        assertTrue(TradingCoachModel.goldLotRiskExample(0.02, 50).contains("$10"))
    }
}
