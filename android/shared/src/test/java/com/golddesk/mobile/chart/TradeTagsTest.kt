package com.golddesk.mobile.chart

import com.golddesk.mobile.chart.TradeTags.Tag
import com.golddesk.mobile.chart.TradeTags.TargetTrade
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class TradeTagsTest {
    @Test fun namesPendingOrderKinds() {
        assertEquals("Buy limit", TradeTags.pendingKindLabel("buy_limit", true))
        assertEquals("Sell stop", TradeTags.pendingKindLabel("SELL_STOP", false))
        assertEquals("Buy stop limit", TradeTags.pendingKindLabel("buy_stop_limit", true))
        assertEquals("Sell order", TradeTags.pendingKindLabel(null, false))
    }

    @Test fun formatsMoneyWithSignAndCurrency() {
        assertEquals("+12.50 GBP", TradeTags.formatMoney(12.5, "GBP"))
        assertEquals("−3.20 USD", TradeTags.formatMoney(-3.2, "USD"))
        assertEquals("0.00 USD", TradeTags.formatMoney(0.001, "USD"))
        assertEquals("+4.00", TradeTags.formatMoney(4.0, null))
        assertEquals("+4.00", TradeTags.formatMoney(4.0, ""))
    }

    @Test fun trimsLots() {
        assertEquals("0.3", TradeTags.formatLots(0.1 + 0.2))
        assertEquals("1", TradeTags.formatLots(1.0))
        assertEquals("0.02", TradeTags.formatLots(0.02))
    }

    @Test fun buildsPositionPendingAndLevelTags() {
        assertEquals("BUY 0.02 · +12.50 GBP", TradeTags.positionTagText(true, 0.02, 12.5, "GBP"))
        assertEquals("SELL 0.01 · −1.00 USD", TradeTags.positionTagText(false, 0.01, -1.0, "USD"))
        assertEquals("Sell limit 0.01", TradeTags.pendingTagText("sell_limit", false, 0.01))
        assertEquals("SL −20.00 GBP", TradeTags.levelTagText("SL", -20.0, "GBP"))
        assertEquals("TP1", TradeTags.levelTagText("TP1", null, "GBP"))
    }

    @Test fun moneyAtLevelFromTickSizeAndValue() {
        assertEquals(20.0, TradeTags.moneyAtLevel(true, 2000.0, 2010.0, 0.02, 0.01, 1.0)!!, 1e-9)
        assertEquals(-10.0, TradeTags.moneyAtLevel(true, 2000.0, 1995.0, 0.02, 0.01, 1.0)!!, 1e-9)
        assertEquals(10.0, TradeTags.moneyAtLevel(false, 2000.0, 1990.0, 0.01, 0.01, 1.0)!!, 1e-9)
    }

    @Test fun moneyAtLevelIsNullWithoutBrokerTerms() {
        assertNull(TradeTags.moneyAtLevel(true, 2000.0, 2010.0, 0.02, null, 1.0))
        assertNull(TradeTags.moneyAtLevel(true, 2000.0, 2010.0, 0.02, 0.01, 0.0))
        assertNull(TradeTags.moneyAtLevel(true, 0.0, 2010.0, 0.02, 0.01, 1.0))
    }

    @Test fun numbersPartialTargetsNearestFirst() {
        val m = TradeTags.targetLabels(listOf(
            TargetTrade(1, false, true, 100.0, 110.0),
            TargetTrade(2, false, true, 100.0, 105.0),
            TargetTrade(3, false, true, 100.0, 120.0),
            TargetTrade(4, false, false, 100.0, 90.0),
            TargetTrade(5, true, true, 95.0, 130.0),
            TargetTrade(6, false, true, 100.0, 0.0),
        ))
        assertEquals("TP1", m[2]); assertEquals("TP2", m[1]); assertEquals("TP3", m[3])
        assertEquals("TP", m[4]); assertEquals("TP", m[5]); assertFalse(m.containsKey(6))
    }

    @Test fun numbersSellTargetsDownward() {
        val m = TradeTags.targetLabels(listOf(TargetTrade(1, false, false, 100.0, 80.0), TargetTrade(2, false, false, 100.0, 90.0)))
        assertEquals("TP1", m[2]); assertEquals("TP2", m[1])
    }

    @Test fun leavesTagsApartAlone() {
        assertEquals(listOf(50f, 100f), TradeTags.stackTags(listOf(Tag(50f, 16f), Tag(100f, 16f)), 300f))
    }

    @Test fun pushesCloseTagsApartKeepingInputOrder() {
        val out = TradeTags.stackTags(listOf(Tag(105f, 16f), Tag(100f, 16f), Tag(102f, 16f)), 300f, 2f)
        val sorted = out.sorted()
        for (i in 1 until sorted.size) assertTrue(sorted[i] - sorted[i - 1] >= 18f - 1e-3f)
        assertEquals(100f, out[1])
    }

    @Test fun keepsTagsInsideThePlot() {
        val out = TradeTags.stackTags(listOf(Tag(295f, 16f), Tag(298f, 16f), Tag(2f, 16f)), 300f, 2f)
        for (y in out) { assertTrue(y - 8f >= 0f); assertTrue(y + 8f <= 300f) }
        assertTrue(abs(out[0] - out[1]) >= 18f - 1e-3f)
    }
}
