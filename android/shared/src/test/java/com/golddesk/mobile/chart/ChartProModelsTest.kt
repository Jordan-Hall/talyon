package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreSpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartProModelsTest {
    private fun sampleSeries(n: Int = 40): BarSeries {
        val s = BarSeries(900)
        val bars = (0 until n).map { i ->
            val o = 2000.0 + i * 2.0
            CoreBar(1_700_000_000L + i * 900L, o, o + 4.0, o - 2.0, o + 2.5, 100.0 + i * 3.0)
        }
        s.replaceAll(bars)
        return s
    }

    @Test
    fun heikinAshiAndRenkoAndRangeComputeCleanly() {
        val s = sampleSeries(40)
        val ha = computeHeikinAshi(s)
        assertEquals(40, ha.size)
        assertTrue(ha.all { it.high >= maxOf(it.open, it.close) && it.low <= minOf(it.open, it.close) })

        val renko = computeRenko(s, brickSize = 5.0)
        assertTrue(renko.size >= 10)
        assertTrue(renko.all { kotlin.math.abs(it.close - it.open) == 5.0 })

        val range = computeRangeBars(s, rangeSize = 10.0)
        assertTrue(range.isNotEmpty())
    }

    @Test
    fun logScaleRoundTripsPriceAccurately() {
        val s = sampleSeries(20)
        val st = ChartState(s)
        st.setSize(400f, 300f)
        st.scaleMode = ScaleMode.LOG
        val p = 2030.0
        val y = st.yOf(p)
        val back = st.priceOf(y)
        assertEquals(p, back, 0.05)
    }

    @Test
    fun riskRewardCalculatesRatioAndSuggestedLots() {
        val spec = CoreSpec(digits = 2, point = 0.01, tickSize = 0.01, tickValue = 1.0, volumeMin = 0.01, volumeStep = 0.01, volumeMax = 100.0)
        val rr = RiskRewardMetrics.compute(isLong = true, entry = 2500.0, stop = 2495.0, target = 2515.0, spec = spec, balance = 10_000.0, riskPct = 1.0)
        assertEquals(3.0, rr.rrRatio, 1e-6)
        assertEquals(5.0, rr.riskPrice, 1e-6)
        assertEquals(15.0, rr.rewardPrice, 1e-6)
        // 1% of 10,000 = $100; $5 move = 500 ticks * $1 = $500/lot -> 0.20 lots
        assertEquals(0.20, rr.suggestedLots, 1e-6)
    }

    @Test
    fun undoRedoStackTracksDrawingChanges() {
        val stack = ChartUndoStack()
        val d1 = listOf(Drawing(id = "a", symbol = "XAUUSD", kind = DrawKind.HLine, points = listOf(Pt(100, 2500.0))))
        val d2 = d1 + Drawing(id = "b", symbol = "XAUUSD", kind = DrawKind.LongPosition, points = listOf(Pt(100, 2500.0), Pt(100, 2495.0), Pt(100, 2515.0)))
        assertFalse(stack.canUndo)
        stack.record(emptyList())
        stack.record(d1)
        assertTrue(stack.canUndo)
        assertEquals(d1, stack.undo(d2))
        assertTrue(stack.canRedo)
        assertEquals(d2, stack.redo(d1))
    }

    @Test
    fun replayStateStepsAndPaperTrades() {
        val bars = (0 until 10).map { i -> CoreBar(1000L + i * 60, 100.0 + i, 102.0 + i, 99.0 + i, 101.0 + i, 10.0) }
        var r = ChartReplayState(active = true, fullBars = bars, cursor = 3)
        assertEquals(3, r.visibleBars.size)
        r = r.openPaper(buy = true)
        r = r.step(4)
        assertEquals(4.0, r.floatingPnl, 1e-6)
        r = r.closePaper()
        assertNull(r.openSideBuy)
        assertEquals(4.0, r.realizedPnl, 1e-6)
    }

    @Test
    fun pineOverlayParsesOutputJsonAndRgbaColors() {
        val raw = """
            {"chart":{"title":"EMA Test","overlay":true,"plots":[{"title":"Fast","color":"#2196F3","width":2.0,"style":"line","overlay":true,"points":[[1000,2500.5],[1900,2505.0]]}],"shapes":[{"time":1900,"price":2505.0,"shape":"triangleup","location":"belowbar","color":"#00FF0080","text":"BUY"}]}}
        """.trimIndent()
        val ov = PineChartOverlay.parseFromRunOutputJson(raw)
        assertNotNull(ov)
        assertEquals("EMA Test", ov!!.title)
        assertEquals(1, ov.plots.size)
        assertEquals(2, ov.plots[0].points.size)
        assertEquals(1, ov.shapes.size)
        assertEquals(0xFF2196F3L, parsePineColor("#2196F3"))
        assertEquals(0x8000FF00L, parsePineColor("#00FF0080"))
    }

    @Test
    fun `a script's table fills its gaps and keeps its corner`() {
        val raw = """{"title":"T","tables":[{"position":"bottom_left","cells":[{"row":0,"col":0,"text":"Trend","bg_color":null},{"row":1,"col":1,"text":"Up","bg_color":"#00FF00"}]},{"position":"top_right","cells":[]}]}"""
        val t = PineChartOverlay.parseFromRunOutputJson(raw)!!.tables.single()
        assertEquals(0f to 1f, t.across to t.down)
        assertEquals(listOf(listOf("Trend", ""), listOf("", "Up")), t.rows.map { r -> r.map { it.text } })
        assertEquals(null, t.rows[0][0].groundHex)
    }
}
