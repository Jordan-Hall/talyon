package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartShownTest {
    @Test fun `a missing switch is shown and only a plain false hides`() {
        assertEquals(setOf("grid"), ChartShown.off("""{"grid":false,"trades":true,"alerts":"false","quotes":0,"new":false}"""))
        for (raw in listOf("", "null", "[]", "{", "7")) assertTrue(raw, ChartShown.off(raw).isEmpty())
    }

    @Test fun `flipping one keeps the rest, known here or not`() {
        val out = ChartShown.with("""{"grid":false,"new":1}""", ChartShown.TRADES, false)
        assertEquals(setOf("grid", "trades"), ChartShown.off(out))
        assertTrue(out.contains("\"new\":1"))
        assertEquals(emptySet<String>(), ChartShown.off(ChartShown.allShown(out)))
        assertTrue(ChartShown.allShown(out).contains("\"new\":1"))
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
