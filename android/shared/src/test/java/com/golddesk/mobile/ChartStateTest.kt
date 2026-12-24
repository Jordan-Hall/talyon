package com.golddesk.mobile

import com.golddesk.mobile.chart.BarSeries
import com.golddesk.mobile.chart.ChartState
import com.golddesk.mobile.chart.niceStep
import com.golddesk.mobile.data.CoreBar
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartStateTest {

    @Test
    fun invalidZoomAndScaleDoNotCorruptViewport() {
        val st = ChartState(series(200))
        st.setSize(800f, 500f)
        val before = listOf(st.firstVisible, st.barsVisible, st.priceMin, st.priceMax)
        st.zoom(Float.POSITIVE_INFINITY, 400f)
        st.zoom(2f, Float.NaN)
        st.scalePrice(Double.NaN)
        st.scalePrice(Double.POSITIVE_INFINITY)
        assertEquals(before, listOf(st.firstVisible, st.barsVisible, st.priceMin, st.priceMax))
        assertFalse(st.priceLocked)
    }

    @Test
    fun lateNativeStudiesCannotReplaceNewerBarsOrAnotherSymbol() {
        val model = com.golddesk.mobile.chart.ChartModel(300)
        val oldSeries = model.series
        val version = oldSeries.version
        val result = com.golddesk.mobile.chart.SeriesCache()
        result.get("ema:20", version) { doubleArrayOf(10.0) }
        model.upsertBar(CoreBar(1000L, 10.0, 11.0, 9.0, 10.0, 1.0))
        assertFalse(model.installStudies(oldSeries, version, result))
        model.resetSeries(300, emptyList())
        assertFalse(model.installStudies(oldSeries, oldSeries.version, result))
        val current = com.golddesk.mobile.chart.SeriesCache()
        current.get("ema:20", model.series.version) { doubleArrayOf(100.0) }
        assertTrue(model.installStudies(model.series, model.series.version, current))
        assertEquals(100.0, model.cache.ready("ema:20", model.series.version)!![0], 0.0)
    }

    @Test
    fun symbolResetCannotReuseAnotherSymbolsIndicators() {
        val model = com.golddesk.mobile.chart.ChartModel(300)
        model.resetSeries(300, listOf(CoreBar(1000L, 10.0, 11.0, 9.0, 10.0, 1.0)))
        val oldVersion = model.series.version
        model.cache.get("ema:20", oldVersion) { doubleArrayOf(10.0) }
        model.resetSeries(300, listOf(CoreBar(1000L, 100.0, 110.0, 90.0, 100.0, 1.0)))
        assertEquals(oldVersion, model.series.version)
        assertEquals(100.0, model.cache.get("ema:20", model.series.version) { doubleArrayOf(100.0) }[0], 0.0)
    }

    @Test
    fun changingTimeframeKeepsPaneGeometryAndClearsOldInteraction() {
        val model = com.golddesk.mobile.chart.ChartModel(300)
        model.state.setSize(900f, 600f)
        model.state.priceAxisPx = 91f
        model.state.subChartFraction = 0.3f
        model.state.subChartPx = 180f
        model.crosshair = 100f to 200f
        model.crosshairAnchor = 50f to 60f
        model.orderSide = true
        model.orderDraft = com.golddesk.mobile.chart.OrderDraft("XAUUSD", true, "stop", 123.0, 0.01)
        model.lineChart = true
        model.resetSeries(900, listOf(CoreBar(1_700_000_000L, 100.0, 102.0, 99.0, 101.0, 1.0)))
        assertEquals(900f, model.state.widthPx, 0f)
        assertEquals(600f, model.state.heightPx, 0f)
        assertEquals(91f, model.state.priceAxisPx, 0f)
        assertEquals(0.3f, model.state.subChartFraction, 0f)
        assertEquals(180f, model.state.subChartPx, 0f)
        assertEquals(900L, model.series.tfSeconds)
        assertEquals(null, model.crosshair)
        assertEquals(null, model.crosshairAnchor)
        assertEquals(null, model.orderSide)
        assertEquals(null, model.orderDraft)
        assertTrue(model.state.isFollowing)
        assertTrue(model.lineChart)
    }

    private fun series(n: Int, tf: Long = 300): BarSeries {
        val s = BarSeries(tf)
        s.replaceAll((0 until n).map { i -> CoreBar(1_700_000_000L + i * tf, 100.0 + i, 101.0 + i, 99.0 + i, 100.5 + i, 1.0) })
        return s
    }

    @Test
    fun seriesUpsertPrependAndTimeIndex() {
        val s = series(10)
        s.upsert(CoreBar(s.times[9], 1.0, 2.0, 0.5, 1.5, 3.0)) // same time → replace
        assertEquals(10, s.size)
        assertEquals(1.5, s.closes[9], 0.0)
        s.upsert(CoreBar(s.times[9] + 300, 5.0, 6.0, 4.0, 5.5, 1.0))
        assertEquals(11, s.size)
        s.upsert(CoreBar(s.times[0], 9.0, 9.0, 9.0, 9.0, 0.0)) // older than the last: ignored
        assertEquals(11, s.size)
        val older = (1..3).map { k -> CoreBar(s.times[0] - k * 300, 1.0, 1.0, 1.0, 1.0, 1.0) }.reversed()
        assertEquals(3, s.prepend(older))
        assertEquals(14, s.size)
        assertTrue(s.times.take(s.size).zipWithNext().all { (a, b) -> a < b })
        assertEquals(3.0, s.indexOfTime(1_700_000_000L), 1e-9)
        assertEquals(3.5, s.indexOfTime(1_700_000_150L), 1e-9)
        assertEquals(s.size - 1 + 2.0, s.indexOfTime(s.times[s.size - 1] + 600), 1e-9)
        assertEquals(-1.0, s.indexOfTime(s.times[0] - 300), 1e-9)
        assertEquals(1_700_000_150L, s.timeOfIndex(3.5))
    }

    @Test
    fun pixelMappingsRoundTrip() {
        val st = ChartState(series(200))
        st.setSize(1000f, 500f)
        // following: the last bar sits rightMarginBars from the right edge
        val lastX = st.xOf(199.0)
        assertTrue("last bar should be on screen near the right", lastX in 800f..1000f)
        val idx = st.indexOf(lastX)
        assertEquals(199.0, idx, 1e-4)
        val y = st.yOf(250.0)
        assertEquals(250.0, st.priceOf(y), 1e-4)
        assertTrue(st.priceMin < st.series.lows[st.firstIndex] && st.priceMax > st.series.highs[st.lastIndex])
    }

    @Test
    fun panZoomAndFollow() {
        val st = ChartState(series(500))
        st.setSize(1000f, 500f)
        assertTrue(st.isFollowing)
        val before = st.firstVisible
        st.pan(200f) // drag right → see older bars
        assertTrue(st.firstVisible < before)
        assertFalse(st.isFollowing)
        st.snapToLatest()
        assertTrue(st.isFollowing)
        val anchorIndexBefore = st.indexOf(600f)
        // Relative to whatever the default is: zooming in by two must halve the
        // window, and pinning the literal meant retuning the default broke this
        // test for no reason.
        val barsBeforeZoom = st.barsVisible
        st.zoom(2f, 600f)
        assertEquals(anchorIndexBefore, st.indexOf(600f), 1e-4)
        assertEquals(barsBeforeZoom / 2, st.barsVisible, 1e-9)
        st.zoom(0.001f, 600f) // clamps to max
        assertEquals(st.maxBarsVisible, st.barsVisible, 1e-9)
        st.zoom(1e9f, 600f)
        assertEquals(st.minBarsVisible, st.barsVisible, 1e-9)
        // cannot scroll past the ends
        st.pan(1e9f)
        assertTrue(st.firstVisible >= -st.barsVisible + 1)
        st.pan(-1e9f)
        assertTrue(st.firstVisible <= 499 + st.rightMarginBars)
    }

    @Test
    fun priceLockAndNiceSteps() {
        val st = ChartState(series(100))
        st.setSize(500f, 500f)
        val (lo, hi) = st.priceMin to st.priceMax
        st.scalePrice(2.0)
        assertTrue(st.priceLocked)
        assertTrue(st.priceMax - st.priceMin > (hi - lo) * 1.9)
        st.pan(50f)
        assertTrue("locked range survives pan", st.priceLocked)
        st.unlockPrice()
        assertFalse(st.priceLocked)
        assertEquals(1.0, niceStep(6.0), 0.0)
        assertEquals(0.5, niceStep(3.0), 0.0)
        assertEquals(20.0, niceStep(100.0), 0.0)
        assertEquals(500.0, niceStep(3000.0), 0.0)
    }

    /**
     * A new bar used to wipe the study cache, so any draw landing before the
     * worker finished showed an empty pane -- a chart that flashes on every
     * tick. The previous generation must stay readable until the new one is in.
     */
    @Test
    fun a_new_bar_does_not_blank_a_study_before_the_worker_catches_up() {
        val cache = com.golddesk.mobile.chart.SeriesCache()
        val first = doubleArrayOf(1.0, 2.0, 3.0)
        assertEquals(first, cache.get("macd-line", 1) { first })
        assertEquals(first, cache.ready("macd-line", 1))

        // A bar arrives: the version moves on and the worker has not run yet.
        cache.get("other", 2) { doubleArrayOf(9.0) }
        // The pane still has something to draw rather than nothing.
        assertEquals(first, cache.ready("macd-line", 2))

        // Once the worker computes it, the fresh values win.
        val second = doubleArrayOf(4.0, 5.0, 6.0)
        assertEquals(second, cache.get("macd-line", 2) { second })
        assertEquals(second, cache.ready("macd-line", 2))
    }
}
