package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartShownTest {
    @Test fun `a missing switch is shown and only a plain false hides`() {
        assertEquals(ChartShown.OPT_IN + "grid", ChartShown.off("""{"grid":false,"trades":true,"alerts":"false","quotes":0,"new":false}"""))
        for (raw in listOf("", "null", "[]", "{", "7")) assertEquals(raw, ChartShown.OPT_IN, ChartShown.off(raw))
    }

    @Test fun `the question before a large order is on until it is turned off`() {
        assertTrue(ChartShown.WARN_SIZE !in ChartShown.off(""))
        assertTrue(ChartShown.WARN_SIZE in ChartShown.off(ChartShown.with("", ChartShown.WARN_SIZE, false)))
    }

    @Test fun `flipping one keeps the rest, known here or not`() {
        val out = ChartShown.with("""{"grid":false,"new":1}""", ChartShown.TRADES, false)
        assertEquals(ChartShown.OPT_IN + setOf("grid", "trades"), ChartShown.off(out))
        assertTrue(out.contains("\"new\":1"))
        assertEquals(ChartShown.OPT_IN, ChartShown.off(ChartShown.allShown(out)))
        assertTrue(ChartShown.allShown(out).contains("\"new\":1"))
    }

    @Test fun `the range and the noisier warnings are off until asked for`() {
        assertEquals(setOf("range", "warn_tiny", "warn_range"), ChartShown.OPT_IN)
        val on = ChartShown.with("", ChartShown.RANGE, true)
        assertTrue(ChartShown.RANGE !in ChartShown.off(on))
        assertTrue(ChartShown.RANGE in ChartShown.off(ChartShown.allShown(on)))
        assertTrue("warn_shuts" !in ChartShown.off(""))
    }

    @Test fun `a ticket shows the most serious warning that is not turned off`() {
        val all = listOf("stuck", "shuts", "range").map { com.golddesk.mobile.data.StopWarning(it, "about $it") }
        assertEquals("stuck", com.golddesk.mobile.data.StopWarnings.first(all, ChartShown.off(""))?.id)
        assertEquals("shuts", com.golddesk.mobile.data.StopWarnings.first(all, ChartShown.off("""{"warn_stuck":false}"""))?.id)
        assertEquals(null, com.golddesk.mobile.data.StopWarnings.first(all.takeLast(1), ChartShown.off("")))
        assertEquals("range", com.golddesk.mobile.data.StopWarnings.first(all.takeLast(1), ChartShown.off("""{"warn_range":true}"""))?.id)
    }

    @Test fun `the shaded range follows on from the shorter time and is the same at any candle length`() {
        fun r(h: Int) = com.golddesk.mobile.data.PriceRange(hours = h, price = 100.0, half50 = h * 1.0, half95 = h * 3.0)
        val boxes = rangeBoxes(listOf(r(24), r(1), r(4)), 900L)
        assertEquals(listOf(0.0 to 4.0, 4.0 to 16.0, 16.0 to 96.0), boxes.map { it.first to it.second })
        assertEquals(listOf(1, 4, 24), boxes.map { it.third.hours })
        assertEquals(1.0, rangeBoxes(listOf(r(1)), 3_600L).single().second, 0.0)
    }

    @Test fun `a stop is asked about once while the price moves by a hair`() {
        val asked = listOf(19.98, 20.0, 20.000000004, 20.03).map { com.golddesk.mobile.ui.aboutDistance(it) }.toSet()
        assertEquals(setOf<Double?>(20.0), asked)
        assertEquals(0.0012, com.golddesk.mobile.ui.aboutDistance(0.00121)!!, 1e-12)
        assertEquals(null, com.golddesk.mobile.ui.aboutDistance(0.0))
    }

    @Test fun `studies have the names the web app gives them`() {
        assertEquals(listOf("ema20", "sma50", "bollinger", "vwap", "vwap7"),
            listOf(Indicator(Indicator.EMA, 20), Indicator(Indicator.SMA, 50), Indicator(Indicator.BB, 20), Indicator(Indicator.VWAP, 1), Indicator(Indicator.VWAP, 7)).map { ChartHidden.of(it) })
        assertEquals("rsi", ChartHidden.of(SubChart(SubChart.RSI, 14)))
        assertEquals("script:x", ChartHidden.script("x"))
    }

    @Test fun `hiding one keeps every other name as it came`() {
        assertEquals("""["later",7,"rsi"]""", ChartHidden.edited("""["later",7]""", "rsi", true))
        assertEquals("""["later",7]""", ChartHidden.edited("""["later",7,"rsi","rsi"]""", "rsi", false))
        assertEquals("""["rsi"]""", ChartHidden.edited("{", "rsi", true))
        assertEquals(setOf("later", "rsi"), ChartHidden.parse("""["later",7,"rsi"]"""))
    }
}
