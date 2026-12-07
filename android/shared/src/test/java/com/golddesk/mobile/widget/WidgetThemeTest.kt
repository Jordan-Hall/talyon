package com.golddesk.mobile.widget

import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetThemeTest {
    @Test
    fun colourBlindSwapsDirectionAndStatusOnly() {
        val normal = WidgetTheme.colours(false)
        val cb = WidgetTheme.colours(true)
        assertEquals(0xFF3FBF7F, normal.up)
        assertEquals(0xFFE0524F, normal.down)
        assertEquals(0xFF4C92F2, cb.up)
        assertEquals(0xFFF0902F, cb.down)
        assertEquals(normal.background, cb.background)
        assertEquals(normal.text, cb.text)
        assertEquals(0xFF0B0F14, normal.background)
    }

    @Test
    fun directionHasADeadBand() {
        val c = WidgetTheme.colours(false)
        assertEquals(c.up, c.direction(1.0))
        assertEquals(c.down, c.direction(-1.0))
        assertEquals(c.text, c.direction(0.001))
        assertEquals(c.text, c.direction(null))
    }

    @Test
    fun accentReadsTheBrandOrFallsBackToGold() {
        assertEquals(0xFFD9A441, WidgetTheme.accent("FFD9A441"))
        assertEquals(0xFF112233, WidgetTheme.accent("#112233"))
        assertEquals(WidgetTheme.GOLD, WidgetTheme.accent("not a colour"))
    }

    @Test
    fun moneyDropsTheCentsWhenNarrow() {
        val s = WidgetSnapshot(equity = 10_240.5, currency = "GBP", today = -3.4)
        assertEquals("£10,240.50", WidgetWords.equityLine(s))
        assertEquals("£10,241", WidgetWords.equityLine(s, cents = false))
        assertEquals("▼ −3 today", WidgetWords.todayLine(s, cents = false))
        assertEquals("▲ +182 today", WidgetWords.todayLine(s.copy(today = 182.3), cents = false))
        assertEquals("0 today", WidgetWords.todayLine(s.copy(today = 0.2), cents = false))
    }

    @Test
    fun lossesUseTheRealMinusSignAndAnArrow() {
        assertEquals("▼ −3.10", WidgetWords.signedMoney(-3.1))
        assertEquals("▲ +12.40", WidgetWords.signedMoney(12.4))
        assertEquals("▼ −1.50%", WidgetWords.change(-1.5))
        assertEquals("▲ +0.42%", WidgetWords.change(0.42))
        assertEquals("—", WidgetWords.change(null))
    }

    @Test
    fun tradeRowSplitsIntoLeftAndRight() {
        val r = WidgetRow(symbol = "XAUUSD", buy = false, lots = 0.02, net = -3.3, noStop = true)
        assertEquals("Sell XAUUSD 0.02 · no stop", TradesWidgetModel.left(r))
        assertEquals("▼ −3.30", TradesWidgetModel.right(r))
        assertEquals("▼ −3", TradesWidgetModel.right(r, cents = false))
    }

    @Test
    fun guardLineAndPercent() {
        val s = WidgetSnapshot(lossUsed = 38.0, lossLimit = 100.0)
        assertEquals("38 of 100 used today", GuardWidgetModel.line(s, cents = false))
        assertEquals("38.00 of 100.00 used today", GuardWidgetModel.line(s, cents = true))
        assertEquals("38%", GuardWidgetModel.percentUsed(0.38f))
        assertEquals("100%", GuardWidgetModel.percentUsed(1.4f))
    }
}
