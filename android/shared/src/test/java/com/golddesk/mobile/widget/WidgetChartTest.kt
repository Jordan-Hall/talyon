package com.golddesk.mobile.widget

import com.golddesk.mobile.data.StrategyWatchRow
import com.golddesk.mobile.ui.Glyph
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The chart geometry, the markets rows, the widget choices and the strategy watch words. */
class WidgetChartTest {
    private val plot = Plot(0f, 0f, 100f, 50f)

    @Test
    fun rangePadsAndKeepsAFlatSeriesDrawable() {
        val r = ChartGeometry.range(listOf(100.0, 110.0), pad = 0.1)!!
        assertEquals(99.0, r.min, 1e-9)
        assertEquals(111.0, r.max, 1e-9)
        val flat = ChartGeometry.range(listOf(50.0, 50.0))!!
        assertTrue(flat.span > 0)
        assertNull(ChartGeometry.range(listOf(Double.NaN, 0.0)))
        // Entry lines widen the range so they can be drawn.
        val withEntry = ChartGeometry.range(listOf(WidgetBar(1, 100.0, 101.0, 99.0, 100.5)), listOf(120.0), pad = 0.0)!!
        assertEquals(120.0, withEntry.max, 1e-9)
    }

    @Test
    fun yPutsTheTopOfTheRangeAtTheTop() {
        val r = PriceRange(100.0, 200.0)
        assertEquals(0f, ChartGeometry.y(200.0, r, plot), 1e-4f)
        assertEquals(50f, ChartGeometry.y(100.0, r, plot), 1e-4f)
        assertEquals(25f, ChartGeometry.y(150.0, r, plot), 1e-4f)
        assertTrue(ChartGeometry.inside(150.0, r))
        assertFalse(ChartGeometry.inside(250.0, r))
    }

    @Test
    fun candlesFillEqualSlotsAndSkipBadBars() {
        val bars = listOf(
            WidgetBar(1, 110.0, 120.0, 100.0, 115.0),
            WidgetBar(2, 0.0, 0.0, 0.0, 0.0),
            WidgetBar(3, 115.0, 118.0, 105.0, 108.0),
        )
        val c = ChartGeometry.candles(bars, plot, PriceRange(100.0, 120.0))
        assertEquals(2, c.size)
        assertEquals(25f, c[0].x, 1e-4f)
        assertEquals(75f, c[1].x, 1e-4f)
        assertEquals(17.5f, c[0].half, 1e-4f)
        assertTrue(c[0].up)
        assertFalse(c[1].up)
        assertEquals(0f, c[0].highY, 1e-4f)
        assertEquals(50f, c[0].lowY, 1e-4f)
        assertTrue(c[0].bodyBottom >= c[0].bodyTop + 1f)
    }

    @Test
    fun lineSpreadsAcrossThePlot() {
        val pts = ChartGeometry.line(listOf(1.0, 2.0, 3.0), plot)
        assertEquals(3, pts.size)
        assertEquals(0f, pts.first().x, 1e-4f)
        assertEquals(100f, pts.last().x, 1e-4f)
        assertTrue(pts.last().y < pts.first().y)
        assertEquals(2, ChartGeometry.line(listOf(5.0), plot).size)
        assertTrue(ChartGeometry.line(emptyList(), plot).isEmpty())
    }

    @Test
    fun bitmapIsCappedAndLabelsNeverOverlap() {
        assertEquals(Pair(800, 400), ChartGeometry.bitmapSize(400f, 200f, 3f))
        assertEquals(Pair(250, 110), ChartGeometry.bitmapSize(250f, 110f, 1f))
        val ys = ChartGeometry.spreadLabels(listOf(10f, 12f, 48f), gap = 10f, top = 0f, bottom = 50f)
        assertEquals(10f, ys[0], 1e-4f)
        assertEquals(20f, ys[1], 1e-4f)
        assertTrue(ys[2] <= 50f && ys[2] - ys[1] >= 10f - 1e-4f)
    }

    @Test
    fun marketsRowsUseTheWatchlistThenTheCandles() {
        val day = 1_800_000_000_000L / 86_400_000L * 86_400_000L
        val now = day + 3_600_000L
        val bars = listOf(WidgetBar(day / 1000 - 900, 95.0, 96.0, 94.0, 95.0), WidgetBar(day / 1000, 100.0, 103.0, 99.0, 102.0))
        val s = WidgetSnapshot(quotes = mapOf("BTCUSD" to WidgetQuote(101.0, 101.5, now, 1)))
        val rows = MarketsWidgetModel.rows(listOf("BTCUSD", "EURUSD"), s, { if (it == "BTCUSD") CandleSet(it, "M15", now, bars) else null }, now)
        assertEquals(2, rows.size)
        assertEquals("101.0", rows[0].price)
        assertEquals(1.0, rows[0].changePct!!, 1e-9)
        assertTrue(rows[0].change.startsWith(Glyph.UP))
        assertEquals(103.0, rows[0].high!!, 1e-9)
        assertEquals("—", rows[1].price)
        assertNull(rows[1].changePct)
        assertEquals(1, MarketsWidgetModel.fit(40f))
        assertEquals(6, MarketsWidgetModel.fit(1000f))
    }

    @Test
    fun choicesRoundTrip() {
        assertEquals(listOf("XAUUSD", "BTCUSD"), WidgetConfig.parseMarkets(" XAUUSD,,BTCUSD,XAUUSD "))
        assertEquals(6, WidgetConfig.parseMarkets("A,B,C,D,E,F,G").size)
        assertEquals(ChartConfig("XAUUSD", "H1"), WidgetConfig.parseChart(WidgetConfig.formatChart(ChartConfig("XAUUSD", "H1"))))
        assertEquals("M15", WidgetConfig.parseChart("XAUUSD|W9")!!.tf)
        assertNull(WidgetConfig.parseChart(""))
    }

    @Test
    fun strategyWatchWords() {
        val setup = StrategyWatchRow(id = "a", name = "H1 breakout", symbol = "BTCUSD", state = "setup", nearness = 1.0)
        val near = StrategyWatchRow(id = "b", name = "Cluster", symbol = "XAUUSD", state = "near", nearness = 0.856)
        val off = StrategyWatchRow(id = "c", name = "Fade", state = "off")
        assertEquals("H1 breakout · BTCUSD", StrategyWatchModel.title(setup))
        assertEquals("Fade", StrategyWatchModel.title(off))
        assertEquals("Setup found", StrategyWatchModel.badge(setup))
        assertEquals("Near · 85%", StrategyWatchModel.badge(near))
        assertEquals("Off", StrategyWatchModel.badge(off))
        assertEquals("1 setup · 1 near", StrategyWatchModel.summary(listOf(setup, near, off)))
        assertEquals("1 watching", StrategyWatchModel.summary(listOf(off)))
        val c = WidgetTheme.colours(false, WidgetTheme.GOLD)
        assertEquals(c.amber, StrategyWatchModel.tone(setup, c))
        assertEquals(c.accent, StrategyWatchModel.tone(near, c))
        assertEquals(listOf(setup), StrategyWatchModel.newlyNear(listOf(near), listOf(setup, near, off)))
        assertNotNull(StrategyWatchModel.EMPTY)
    }
}
