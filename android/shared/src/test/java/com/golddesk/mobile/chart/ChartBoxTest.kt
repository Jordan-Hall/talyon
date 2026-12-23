package com.golddesk.mobile.chart

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CorePosition
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The first half is web/src/chart/chartBox.test.ts: both apps must put a box in the same place. */
class ChartBoxTest {
    private val plotW = 1000f
    private val plotH = 500f
    private val box = ChartBox(0.3, 0.3, 0.4, 0.4)
    private fun ChartBox.drag(g: BoxGrip, dx: Float, dy: Float) = dragged(g, dx, dy, plotW, plotH, 70f, 40f)

    @Test fun `it moves without changing size and settles on an edge`() {
        assertEquals(ChartBox(0.4, 0.2, 0.4, 0.4), box.drag(BoxGrip.MOVE, 100f, -50f))
        assertEquals(0.0, box.drag(BoxGrip.MOVE, -290f, 0f).x, 0.0)
        assertEquals(ChartBox(0.0, 0.41, 1.0, 0.18), ChartBox.VOLUME.drag(BoxGrip.MOVE, 0f, -205f))
    }

    @Test fun `only the held edges change`() {
        assertEquals(ChartBox(0.4, 0.3, 0.3, 0.4), box.drag(BoxGrip.W, 100f, 99f))
        assertEquals(ChartBox(0.3, 0.3, 0.5, 0.5), box.drag(BoxGrip.SE, 100f, 50f))
    }

    @Test fun `it stays on the chart and never shrinks away`() {
        // The last is a hair too wide, which a saved box is allowed to be.
        for (grip in BoxGrip.entries) for (from in listOf(box, ChartBox.VOLUME, ChartBox(0.0, 0.0, 1.0005, 1.0005)))
            for (dx in listOf(-9999f, 0f, 9999f)) for (dy in listOf(-9999f, 0f, 9999f)) {
                val b = from.drag(grip, dx, dy)
                assertEquals("$grip $dx $dy", b, ChartBoxStore.parse(ChartBoxStore.encode(b)))
                assertTrue(b.w * plotW >= 69.8 && b.h * plotH >= 39.8)
            }
    }

    @Test fun `each step without dragging does what it says from any edge`() {
        fun ChartBox.step(s: BoxStep) = stepped(s, plotW, plotH, 70f, 40f)
        val v = ChartBox.VOLUME
        assertEquals(0.77, v.step(BoxStep.UP).y, 1e-9)
        assertEquals(ChartBox(0.0, 0.77, 1.0, 0.23), v.step(BoxStep.TALLER))
        assertEquals(ChartBox(0.0, 0.87, 1.0, 0.13), v.step(BoxStep.SHORTER))
        assertEquals(0.95, v.step(BoxStep.NARROWER).w, 1e-9)
        val corner = ChartBox(0.6, 0.6, 0.4, 0.4)
        assertEquals(ChartBox(0.55, 0.6, 0.45, 0.4), corner.step(BoxStep.WIDER))
        assertEquals(ChartBox(0.65, 0.6, 0.35, 0.4), corner.step(BoxStep.NARROWER))
        assertEquals(0.05, ChartBox(0.0, 0.0, 0.4, 0.4).step(BoxStep.RIGHT).x, 1e-9)
    }

    @Test fun `a saved place that would not fit is refused`() {
        for (bad in listOf("", "null", "4", "[]", "{}", "nonsense", """{"x":0.3,"y":0.3,"w":0,"h":0.4}""", """{"x":-0.1,"y":0,"w":0.4,"h":0.4}""",
            """{"x":0.8,"y":0,"w":0.4,"h":0.4}""", """{"x":0,"y":0,"w":0.4,"h":"1"}""", """{"x":0,"y":0,"w":0.4}""", """{"x":0,"y":0,"w":1e999,"h":1}"""))
            assertNull(bad, ChartBoxStore.volume(bad))
        assertEquals(ChartBox.VOLUME, ChartBoxStore.volume("""{"x":0,"y":0.82,"w":1,"h":0.18}"""))
        assertEquals("""{"x":0,"y":0.82,"w":1,"h":0.18}""", ChartBoxStore.encode(ChartBox.VOLUME).toString())
    }

    @Test fun `saving one study leaves the others as they came`() {
        val raw = """{"rsi":{"x":0,"y":0,"w":0.5,"h":0.5},"later_study":{"x":9,"shape":"round"},"a-b":7}"""
        assertEquals(setOf("rsi"), ChartBoxStore.studies(raw).keys)
        val out = Json.parseToJsonElement(ChartBoxStore.withStudy(raw, "macd", box)).jsonObject
        assertEquals(setOf("rsi", "later_study", "a-b", "macd"), out.keys)
        assertEquals(Json.parseToJsonElement(raw).jsonObject["later_study"], out["later_study"])
        assertEquals(setOf("later_study", "a-b"), Json.parseToJsonElement(ChartBoxStore.withStudy(raw, "rsi", null)).jsonObject.keys)
        assertEquals(mapOf("macd" to box), ChartBoxStore.studies(ChartBoxStore.withStudy("", "macd", box)))
    }

    @Test fun `a study dropped on the chart lands under the finger and stays on it`() {
        assertEquals(ChartBox(0.1, 0.5, 0.68, 0.24), droppedBox(0, Offset(100f, 250f), plotW, plotH))
        assertEquals(ChartBox(0.32, 0.76, 0.68, 0.24), droppedBox(0, Offset(990f, 499f), plotW, plotH))
        assertEquals(ChartBox(0.3, 0.24, 0.68, 0.24), ChartBox.first(5))
    }

    // ---- whose touch it is ----

    private val target = 48f
    private fun place(id: String, b: ChartBox, named: Boolean = true): StudyPlace {
        val r = b.rect(plotW, plotH)
        return StudyPlace(id, id, b, true, r, if (named) Rect(r.left, r.top, r.left + 80f, r.top + target) else null)
    }
    private fun grab(places: List<StudyPlace>, selected: String?, x: Float, y: Float) = boxGrabAt(places, selected, x, y, plotW + 60f, plotH + 20f, target)

    @Test fun `without handles only the name is held and the candles under a box still pan`() {
        val p = listOf(place("rsi", box))
        assertEquals(BoxGrip.MOVE, grab(p, null, 310f, 160f)?.grip)
        assertNull(grab(p, null, 500f, 250f))
        assertNull(grab(p, null, 695f, 345f))
        assertNull(grab(listOf(place("v", box, named = false)), null, 310f, 160f))
    }

    @Test fun `with handles the edges size it, the middle moves it and the rest is the chart's`() {
        val p = listOf(place("rsi", box))
        val at = mapOf(
            (300f to 150f) to BoxGrip.NW, (700f to 150f) to BoxGrip.NE, (300f to 350f) to BoxGrip.SW, (715f to 365f) to BoxGrip.SE,
            (500f to 140f) to BoxGrip.N, (500f to 360f) to BoxGrip.S, (285f to 250f) to BoxGrip.W, (690f to 250f) to BoxGrip.E, (500f to 250f) to BoxGrip.MOVE,
        )
        for ((xy, grip) in at) assertEquals("$xy", grip, grab(p, "rsi", xy.first, xy.second)?.grip)
        assertNull(grab(p, "rsi", 500f, 60f))
        assertNull(grab(p, "rsi", 800f, 250f))
    }

    @Test fun `an edge on the side of the screen is still a finger wide and a small box can still be moved`() {
        val v = listOf(place("v", ChartBox(0.0, 0.3, 1.0, 0.4)))
        assertEquals(BoxGrip.W, grab(v, "v", 47f, 250f)?.grip)
        val small = listOf(place("s", ChartBox(0.0, 0.0, 0.07, 0.08)))
        assertEquals(BoxGrip.MOVE, grab(small, "s", 35f, 20f)?.grip)
        assertEquals(BoxGrip.SE, grab(small, "s", 85f, 55f)?.grip)
    }

    @Test fun `an edge does not reach over the name of the study beside it`() {
        val pane = StudyPlace("macd", "macd", null, false, Rect(0f, 500f, 1000f, 520f), Rect(0f, 500f, 80f, 520f))
        val p = listOf(place("v", ChartBox.VOLUME), pane)
        assertEquals("macd", grab(p, "v", 40f, 510f)?.place?.id)
        assertEquals(BoxGrip.S, grab(p, "v", 500f, 510f)?.grip)
        assertEquals("v", grab(p, "v", 40f, 495f)?.place?.id)
    }

    private fun model() = ChartModel(900).apply {
        symbol = "XAUUSD"
        state.setSize(plotW + state.priceAxisPx, plotH + state.timeAxisPx)
        setBars((0 until 100).map { CoreBar(it * 900L, 100.0, 110.0, 90.0, 100.0, 1.0) })
        studyBoxes = mapOf("rsi" to box)
        studyPlaces = listOf(place("rsi", box))
    }

    @Test fun `a box is asked before a trade line that crosses it`() {
        val m = model()
        val y = 160f
        m.positions = listOf(CorePosition(1, "XAUUSD", "buy", 0.1, 100.0, m.state.priceOf(y), 0.0))
        assertTrue(m.hitAt(310f, y, 21f) is ChartModel.Target.Trade)
        assertEquals("rsi", m.boxGrabAt(310f, y, target)?.place?.id)
        // Away from the name the stop is still there to drag.
        assertNull(m.boxGrabAt(600f, y, target))
        m.selectedBox = "rsi"
        assertNotNull(m.boxGrabAt(600f, y, target))
    }

    @Test fun `a drawing tool and the crosshair keep the whole chart`() {
        val m = model()
        m.selectedBox = "rsi"
        m.crosshair = 1f to 1f
        assertNull(m.boxGrabAt(310f, 160f, target))
        assertNull(m.shownBox)
        m.crosshair = null
        m.tool = DrawKind.HLine
        assertNull(m.boxGrabAt(310f, 160f, target))
        assertNull(m.shownBox)
    }

    @Test fun `a placed study leaves its pane and a second of its kind keeps one`() {
        val m = model()
        m.subCharts = SubChart.parse("rsi:14,macd:14,rsi:7")
        assertEquals(listOf("rsi:14"), m.boxedStudies.map { it.id })
        assertEquals(listOf("macd:14", "rsi:7"), m.panes.map { it.id })
        m.studyBoxes = emptyMap()
        assertEquals(3, m.panes.size)
        // No handles are left behind for a study that is not on a box any more.
        m.selectedBox = "rsi"; m.studyPlaces = emptyList()
        assertNull(m.shownBox)
    }

    @Test fun `a box under a finger shows where it is but is not yet saved`() {
        val m = model()
        m.boxDraft = "rsi" to ChartBox.VOLUME
        assertEquals(ChartBox.VOLUME, m.boxOf("rsi"))
        m.boxDraft = null
        assertEquals(box, m.boxOf("rsi"))
        assertNotEquals(box, m.boxOf(ChartBoxStore.DOCKED_VOLUME))
    }
}
