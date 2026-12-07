package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.Pt
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartWorkspaceMergeTest {
    private fun obj(s: String) = Json.parseToJsonElement(s).jsonObject
    private fun line(id: String, price: Double = 1.0) = Drawing(id = id, symbol = "XAUUSD+", kind = DrawKind.HLine, points = listOf(Pt(10, price)))
    private fun saved(vararg d: Drawing) = JsonArray(d.map { ChartWorkspaceMerge.encode(it) })

    @Test fun `a change here and a change elsewhere are both kept`() {
        val out = ChartWorkspaceMerge.merge(
            obj("""{"indicators":"ema:20,ema:50","line_chart":false,"rust_studies":["tpo"]}"""),
            obj("""{"indicators":"ema:20,bb:20","line_chart":false,"rust_studies":[]}"""),
            obj("""{"indicators":"ema:20,ema:50,vwap:1","line_chart":true,"rust_studies":["tpo","supertrend"],"views":[1]}"""),
        )
        assertEquals(obj("""{"indicators":"ema:20,vwap:1,bb:20","line_chart":true,"rust_studies":["supertrend"],"views":[1]}"""), out)
    }

    @Test fun `before the first sync the saved chart wins but a missing key keeps this phone's`() {
        val out = ChartWorkspaceMerge.merge(null, obj("""{"indicators":"ema:9","chart_split":"x"}"""), obj("""{"indicators":"ema:20"}"""))
        assertEquals(obj("""{"indicators":"ema:20","chart_split":"x"}"""), out)
    }

    @Test fun `a script edited here keeps one edited elsewhere`() {
        val out = ChartWorkspaceMerge.merge(
            obj("""{"pine_scripts":[{"id":"a","v":1},{"id":"b","v":1}]}"""),
            obj("""{"pine_scripts":[{"id":"a","v":2},{"id":"b","v":1}]}"""),
            obj("""{"pine_scripts":[{"id":"a","v":1},{"id":"b","v":9}]}"""),
        )
        assertEquals(obj("""{"pine_scripts":[{"id":"a","v":2},{"id":"b","v":9}]}"""), out)
    }

    @Test fun `drawings survive the round trip`() {
        val d = line("a").copy(color = 0xFF12AB00, text = "hi", locked = true, timeframe = "H1", keepPrivate = true)
        assertEquals(d, ChartWorkspaceMerge.decode(ChartWorkspaceMerge.encode(d), "XAUUSD+"))
        assertNull(ChartWorkspaceMerge.decode(obj("""{"id":"x","tool":"unknown","points":[{"time":1,"price":2}]}"""), "X"))
        assertEquals("XAUUSD", ChartWorkspaceMerge.marketKey("XAUUSDm"))
    }

    @Test fun `drawings added, moved and deleted on either side`() {
        val base = saved(line("same"), line("moved"), line("goneHere"), line("goneThere"))
        val unknown = obj("""{"id":"u","tool":"unknown"}""")
        val remote = saved(line("same", 5.0), line("moved"), line("goneHere"), line("web")) + unknown
        val c = ChartWorkspaceMerge.mergeDrawings(base, listOf(line("same"), line("moved", 2.0), line("goneThere"), line("new")), remote, "XAUUSD+")
        assertEquals(listOf(line("same", 5.0), line("web")), c.put)
        assertEquals(listOf("goneThere"), c.delete)
        assertEquals(saved(line("same", 5.0), line("moved", 2.0), line("web")) + unknown + saved(line("new")), c.saved)
    }

    @Test fun `the first sync joins both sides and deletes nothing`() {
        val c = ChartWorkspaceMerge.mergeDrawings(null, listOf(line("phone")), saved(line("web")), "XAUUSD+")
        assertEquals(listOf(line("web")), c.put)
        assertTrue(c.delete.isEmpty())
        assertEquals(saved(line("web"), line("phone")).toList(), c.saved)
    }
}
