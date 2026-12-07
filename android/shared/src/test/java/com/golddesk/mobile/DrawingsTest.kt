package com.golddesk.mobile

import com.golddesk.mobile.chart.BarSeries
import com.golddesk.mobile.chart.ChartState
import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.DrawingGeometry
import com.golddesk.mobile.chart.Hit
import com.golddesk.mobile.chart.Pt
import com.golddesk.mobile.chart.magnetPrice
import com.golddesk.mobile.data.CoreBar
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DrawingsTest {

    private fun state(): ChartState {
        val s = BarSeries(60)
        s.replaceAll((0 until 100).map { i -> CoreBar(1_000_000L + i * 60, 100.0, 110.0, 90.0, 105.0, 1.0) })
        val st = ChartState(s)
        st.setSize(1000f, 500f)
        st.priceLocked = true
        st.scalePrice(1.0) // keep 90..110-ish range fixed
        return st
    }

    @Test
    fun trendLineHitsBodyAndHandles() {
        val st = state()
        val d = Drawing(symbol = "XAUUSD", kind = DrawKind.TrendLine, points = listOf(Pt(1_000_000L + 10 * 60, 95.0), Pt(1_000_000L + 60 * 60, 105.0)))
        val (x1, y1) = DrawingGeometry.px(st, d.points[0])
        val (x2, y2) = DrawingGeometry.px(st, d.points[1])
        assertEquals(Hit.Handle(0), DrawingGeometry.hitTest(d, st, x1 + 3f, y1 - 3f))
        assertEquals(Hit.Handle(1), DrawingGeometry.hitTest(d, st, x2, y2))
        val mx = (x1 + x2) / 2; val my = (y1 + y2) / 2
        assertEquals(Hit.Body, DrawingGeometry.hitTest(d, st, mx, my + 5f))
        assertNull(DrawingGeometry.hitTest(d, st, mx, my + 200f))
        // beyond the second anchor a trend line ends; a ray continues
        val beyondX = x2 + 100f
        val slope = (y2 - y1) / (x2 - x1)
        val beyondY = y2 + slope * 100f
        assertNull(DrawingGeometry.hitTest(d, st, beyondX, beyondY))
        val ray = d.copy(kind = DrawKind.Ray)
        assertEquals(Hit.Body, DrawingGeometry.hitTest(ray, st, beyondX, beyondY))
    }

    @Test
    fun horizontalVerticalRectAndFib() {
        val st = state()
        val h = Drawing(symbol = "X", kind = DrawKind.HLine, points = listOf(Pt(1_000_000L, 100.0)))
        val y = st.yOf(100.0)
        assertEquals(Hit.Body, DrawingGeometry.hitTest(h, st, 5f, y + 4f))
        assertEquals(Hit.Body, DrawingGeometry.hitTest(h, st, 900f, y))
        assertNull(DrawingGeometry.hitTest(h, st, 900f, y + 100f))
        val hr = h.copy(kind = DrawKind.HRay, points = listOf(Pt(1_000_000L + 50 * 60, 100.0)))
        val xStart = st.xOfTime(1_000_000L + 50 * 60)
        assertNull(DrawingGeometry.hitTest(hr, st, xStart - 100f, y))
        assertEquals(Hit.Body, DrawingGeometry.hitTest(hr, st, xStart + 100f, y))
        val v = Drawing(symbol = "X", kind = DrawKind.VLine, points = listOf(Pt(1_000_000L + 40 * 60, 0.0)))
        val vx = st.xOfTime(1_000_000L + 40 * 60)
        assertEquals(Hit.Body, DrawingGeometry.hitTest(v, st, vx + 3f, 10f))
        val r = Drawing(symbol = "X", kind = DrawKind.Rect, points = listOf(Pt(1_000_000L + 20 * 60, 95.0), Pt(1_000_000L + 40 * 60, 105.0)))
        assertEquals(Hit.Body, DrawingGeometry.hitTest(r, st, st.xOfTime(1_000_000L + 30 * 60), st.yOf(100.0)))
        assertNull(DrawingGeometry.hitTest(r, st, st.xOfTime(1_000_000L + 80 * 60), st.yOf(100.0)))
        val f = r.copy(kind = DrawKind.Fib)
        val prices = DrawingGeometry.fibPrices(f)
        assertEquals(7, prices.size)
        assertEquals(100.0, prices.first { it.first == 0.5 }.second, 1e-9)
        assertEquals(Hit.Body, DrawingGeometry.hitTest(f, st, st.xOfTime(1_000_000L + 30 * 60), st.yOf(100.0)))
    }

    @Test
    fun moveAndCoreRoundTrip() {
        val d = Drawing(symbol = "XAUUSD", kind = DrawKind.TrendLine, points = listOf(Pt(10, 1.0), Pt(20, 2.0)), color = 0xFF00FF00, width = 3f, locked = true, text = "t", source = "auto")
        val moved = DrawingGeometry.move(d, 5, 0.5)
        assertEquals(listOf(Pt(15, 1.5), Pt(25, 2.5)), moved.points)
        val resized = DrawingGeometry.moveHandle(d, 1, Pt(99, 9.0))
        assertEquals(Pt(99, 9.0), resized.points[1])
        assertEquals(Pt(10, 1.0), resized.points[0])
        val core = d.toCore()
        assertEquals("trend_line", core.kind)
        // The time half must go out as a whole number: the engine's tuple is
        // (i64, f64) and refuses "10.0", which silently broke every drawing.
        assertEquals("[[10,1.0],[20,2.0]]", core.points.joinToString(",", "[", "]") { it.toString() })
        val back = Drawing.fromCore(core)
        assertEquals(d, back)
    }

    @Test
    fun fibExtensionProjectsTheMeasuredMoveFromTheThirdPoint() {
        // a 100-point move up, retraced to 1050: the 1.0 extension is 1150
        val d = Drawing(
            symbol = "XAUUSD", kind = DrawKind.FibExt,
            points = listOf(Pt(10, 1000.0), Pt(20, 1100.0), Pt(30, 1050.0)),
        )
        val levels = DrawingGeometry.fibExtPrices(d).toMap()
        assertEquals(1050.0, levels[0.0]!!, 1e-9)
        assertEquals(1150.0, levels[1.0]!!, 1e-9)
        assertEquals(1211.8, levels[1.618]!!, 1e-6)
        // a down move projects downward
        val down = d.copy(points = listOf(Pt(10, 1100.0), Pt(20, 1000.0), Pt(30, 1050.0)))
        assertEquals(950.0, DrawingGeometry.fibExtPrices(down).toMap()[1.0]!!, 1e-9)
        assertEquals(emptyList<Pair<Double, Double>>(), DrawingGeometry.fibExtPrices(d.copy(points = d.points.take(2))))
    }

    @Test
    fun channelRailIsParallelToItsBaseLine() {
        // base rises 10px over 100px; the third point sits 30px below it
        val a = 0f to 100f
        val b = 100f to 90f
        assertEquals(95f, DrawingGeometry.projected(a, b, 50f), 1e-4f)
        // a vertical base cannot be projected, and must not divide by zero
        assertEquals(100f, DrawingGeometry.projected(a, 0f to 50f, 20f), 1e-4f)
    }

    @Test
    fun newToolsSurviveTheWireAndKnowHowManyPointsTheyNeed() {
        assertEquals(3, DrawKind.FibExt.points)
        assertEquals(3, DrawKind.Channel.points)
        assertEquals(2, DrawKind.Arrow.points)
        assertEquals(2, DrawKind.Ellipse.points)
        for (kind in DrawKind.entries) {
            assertEquals(kind, DrawKind.fromWire(kind.wire))
        }
    }

    @Test
    fun levelAtInterpolatesALineAndStopsWhereTheShapeDoes() {
        val h = Drawing(symbol = "XAUUSD", kind = DrawKind.HLine, points = listOf(Pt(10, 2000.0)))
        assertEquals(2000.0, DrawingGeometry.levelAt(h, 999)!!, 1e-9)

        // 1000 -> 2000 between t=0 and t=100
        val line = Drawing(symbol = "XAUUSD", kind = DrawKind.TrendLine, points = listOf(Pt(0, 1000.0), Pt(100, 2000.0)))
        assertEquals(1500.0, DrawingGeometry.levelAt(line, 50)!!, 1e-9)
        // a trend line has ends; beyond them it marks nothing
        assertNull(DrawingGeometry.levelAt(line, 150))
        assertNull(DrawingGeometry.levelAt(line, -1))

        // a ray keeps going
        val ray = line.copy(kind = DrawKind.Ray)
        assertEquals(2500.0, DrawingGeometry.levelAt(ray, 150)!!, 1e-9)

        // shapes without one level say so rather than guessing
        assertNull(DrawingGeometry.levelAt(line.copy(kind = DrawKind.Rect), 50))
        // and a vertical line cannot be divided by its own zero span
        assertEquals(1000.0, DrawingGeometry.levelAt(line.copy(points = listOf(Pt(5, 1000.0), Pt(5, 2000.0))), 5)!!, 1e-9)
    }

    @Test
    fun alertAndTimeframeSurviveTheRoundTrip() {
        val d = Drawing(
            symbol = "XAUUSD", kind = DrawKind.HLine, points = listOf(Pt(10, 2000.0)),
            alert = true, timeframe = "H1",
        )
        val back = Drawing.fromCore(d.toCore())
        assertEquals(d, back)
        // an older drawing without the fields still loads
        val legacy = d.toCore().let { c -> c.copy(props = kotlinx.serialization.json.buildJsonObject { }) }
        val loaded = Drawing.fromCore(legacy)
        assertEquals(false, loaded.alert)
        assertEquals("", loaded.timeframe)
    }

    @Test
    fun magnetSnapsToNearestOhlcWithinTolerance() {
        val st = state()
        val s = st.series
        val near = magnetPrice(s, 10.0, 109.6, st)
        assertEquals(110.0, near, 1e-9)
        // 102.5 is >18px from both 100 (open) and 105 (close) on a ~23-unit / 500px scale
        assertEquals(102.5, magnetPrice(s, 10.0, 102.5, st), 1e-9)
        assertEquals(97.0, magnetPrice(s, -5.0, 97.0, st), 1e-9)
        assertTrue(st.priceMax - st.priceMin < 30.0)
    }
}
