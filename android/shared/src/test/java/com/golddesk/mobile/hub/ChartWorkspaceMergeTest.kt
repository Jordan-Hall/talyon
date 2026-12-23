package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.Pt
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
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

    @Test fun `study lengths are joined study by study and setting by setting`() {
        fun merged(base: String?, here: String, there: String) = ChartWorkspaceMerge.merge(base?.let { obj("""{"chart_study_settings":$it}""") }, obj("""{"chart_study_settings":$here}"""), obj("""{"chart_study_settings":$there}"""))["chart_study_settings"]
        assertEquals(obj("""{"macd":{"fast":5,"slow":30},"new_one":{"x":[1]}}"""), merged("{}", """{"macd":{"fast":5}}""", """{"macd":{"slow":30},"new_one":{"x":[1]}}"""))
        // Back at the usual here: it goes there too, and only that.
        assertEquals(obj("""{"mfi":{"period":5}}"""), merged("""{"macd":{"fast":5}}""", "null", """{"macd":{"fast":5},"mfi":{"period":5}}"""))
        assertEquals(obj("""{"macd":{"later":1}}"""), merged("""{"macd":{"fast":5}}""", "{}", """{"macd":{"fast":5,"later":1}}"""))
        assertEquals(obj("""{"mfi":{"period":7}}"""), merged(null, """{"mfi":{"period":5}}""", """{"mfi":{"period":7}}"""))
        assertEquals(obj("""{"mfi":{"period":7}}"""), merged("""{"mfi":{"period":5}}""", """{"mfi":{"period":5}}""", """{"mfi":{"period":7}}"""))
        assertNull(ChartWorkspaceMerge.merge(obj("""{"chart_study_settings":null}"""), obj("""{"chart_study_settings":null}"""), obj("{}"))["chart_study_settings"])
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

    // ---- where volume and the lower studies sit ----

    private val a = """{"x":0,"y":0,"w":0.5,"h":0.5}"""
    private val b = """{"x":0.5,"y":0,"w":0.5,"h":0.5}"""
    private fun boxes(base: String?, local: String, remote: String) =
        ChartWorkspaceMerge.merge(base?.let { obj("""{"chart_study_boxes":$it}""") } ?: JsonObject(emptyMap()), obj("""{"chart_study_boxes":$local}"""), obj(remote))
    private fun volume(base: String?, local: String, remote: String) =
        ChartWorkspaceMerge.merge(base?.let { obj("""{"chart_volume_box":$it}""") } ?: JsonObject(emptyMap()), obj("""{"chart_volume_box":$local}"""), obj(remote))

    @Test fun `studies placed here and elsewhere both stay where they were put`() {
        assertEquals(obj("""{"chart_study_boxes":{"rsi":$b,"macd":$b,"new_one":{"z":1}}}"""),
            boxes("""{"rsi":$a}""", """{"rsi":$b}""", """{"chart_study_boxes":{"rsi":$a,"macd":$b,"new_one":{"z":1}}}"""))
        // Put back here, moved there: only the one put back goes.
        assertEquals(obj("""{"chart_study_boxes":{"macd":$b}}"""),
            boxes("""{"rsi":$a,"macd":$a}""", """{"macd":$a}""", """{"chart_study_boxes":{"rsi":$a,"macd":$b}}"""))
        // Put back there and untouched here.
        assertEquals(obj("""{"chart_study_boxes":{}}"""), boxes("""{"rsi":$a}""", """{"rsi":$a}""", """{"chart_study_boxes":{}}"""))
        assertEquals(obj("{}"), boxes("""{"rsi":$a}""", """{"rsi":$a}""", "{}"))
        assertEquals(obj("""{"chart_study_boxes":{"rsi":$a}}"""), boxes("null", """{"rsi":$a}""", "{}"))
    }

    @Test fun `the first sync joins the placed studies and saves nothing when there are none`() {
        assertEquals(obj("""{"chart_study_boxes":{"rsi":$b,"macd":$a}}"""), boxes(null, """{"rsi":$a,"macd":$a}""", """{"chart_study_boxes":{"rsi":$b}}"""))
        assertEquals(obj("{}"), boxes(null, "null", "{}"))
        assertEquals(obj("{}"), volume(null, "null", "{}"))
        // Not a set of boxes at all: left as it is until something is moved here.
        assertEquals(obj("""{"chart_study_boxes":[1]}"""), boxes("null", "null", """{"chart_study_boxes":[1]}"""))
    }

    @Test fun `volume put back on either side stays put back`() {
        assertEquals(obj("""{"chart_volume_box":null}"""), volume(a, "null", """{"chart_volume_box":$a}"""))
        assertEquals(obj("""{"chart_volume_box":null}"""), volume(a, a, """{"chart_volume_box":null}"""))
        assertEquals(obj("{}"), volume(a, a, "{}"))
        assertEquals(obj("""{"chart_volume_box":$b}"""), volume(a, b, """{"chart_volume_box":null}"""))
        assertEquals(obj("""{"chart_volume_box":$b}"""), volume("null", "null", """{"chart_volume_box":$b}"""))
    }

    @Test fun `boxes come through the shared settings as they were and a bad one stops nothing else`() {
        val raw = """{"indicators":"ema:20","volume_placement":"bottom","chart_volume_box":$a,"chart_study_boxes":{"rsi":$b,"new_one":[1]}}"""
        val read = ChartWorkspaceSync.parseEnvelope("""{"workspace":{"version":3,"workspace":$raw}}""")
        val again = ChartWorkspaceSync.encode(read.payload)
        assertEquals(obj(raw)["chart_volume_box"], again["chart_volume_box"])
        assertEquals(obj(raw)["chart_study_boxes"], again["chart_study_boxes"])
        for (bad in listOf("null", "7", "[]", "\"x\"")) {
            val e = ChartWorkspaceSync.parseEnvelope("""{"workspace":{"workspace":{"indicators":"ema:20","chart_volume_box":$bad,"chart_study_boxes":$bad}}}""")
            assertEquals("ema:20", e.payload.indicators)
        }
        assertEquals("ema:20", ChartWorkspaceSync.parseEnvelope("""{"workspace":{"workspace":{"indicators":"ema:20"}}}""").payload.indicators)
    }

    // ---- what is hidden, what is shown, the trade bar and the scripts taken off ----

    private fun one(key: String, base: String?, local: String, remote: String?) = ChartWorkspaceMerge.merge(
        base?.let { obj("""{"$key":$it}""") } ?: JsonObject(emptyMap()), obj("""{"$key":$local}"""), if (remote == null) obj("{}") else obj("""{"$key":$remote}"""))

    @Test fun `hidden here and hidden elsewhere are both kept`() {
        assertEquals(obj("""{"chart_hidden":["later","macd","ema20"]}"""), one("chart_hidden", """["rsi"]""", """["ema20"]""", """["later","rsi","macd"]"""))
        assertEquals(obj("""{"chart_hidden":["rsi","ema20"]}"""), one("chart_hidden", null, """["ema20"]""", """["rsi"]"""))
        assertEquals(obj("{}"), one("chart_hidden", null, "[]", null))
        // Shown again here while it was still hidden there.
        assertEquals(obj("""{"chart_hidden":[]}"""), one("chart_hidden", """["rsi"]""", "[]", """["rsi"]"""))
        // Not a list at all: left as it is until something is hidden here.
        assertEquals(obj("""{"chart_hidden":7}"""), one("chart_hidden", "[]", "[]", "7"))
        assertEquals(obj("""{"chart_hidden":["rsi"]}"""), one("chart_hidden", "[]", """["rsi"]""", "7"))
    }

    @Test fun `each switch is merged on its own and one only another app knows stays`() {
        assertEquals(obj("""{"chart_show":{"grid":false,"new":1,"trades":false}}"""),
            one("chart_show", """{"grid":true}""", """{"grid":true,"trades":false}""", """{"grid":false,"new":1}"""))
        assertEquals(obj("{}"), one("chart_show", "{}", "{}", null))
    }

    @Test fun `the trade bar's place follows the last change`() {
        assertEquals(obj("""{"chart_trade_bar":"hidden"}"""), one("chart_trade_bar", "\"top\"", "\"hidden\"", "\"top\""))
        assertEquals(obj("""{"chart_trade_bar":"chart"}"""), one("chart_trade_bar", "\"top\"", "\"top\"", "\"chart\""))
        assertEquals(obj("""{"chart_trade_bar":null}"""), one("chart_trade_bar", "\"top\"", "null", "\"top\""))
        assertEquals(obj("{}"), one("chart_trade_bar", null, "null", null))
    }

    private fun script(id: String, v: Int = 1) = """{"id":"$id","v":$v}"""
    private fun ids(o: JsonObject) = (o["pine_off"] as JsonArray).map { PineShelf.id(it) }

    @Test fun `scripts taken off on two devices are both kept, newest first`() {
        assertEquals(listOf("mine", "theirs", "old"), ids(one("pine_off", "[${script("old")}]", "[${script("mine")},${script("old")}]", "[${script("theirs")},${script("old")}]")))
        // Deleted for good here.
        assertEquals(listOf("theirs"), ids(one("pine_off", "[${script("old")}]", "[]", "[${script("theirs")},${script("old")}]")))
    }

    @Test fun `only the oldest falls off a full shelf`() {
        val full = (1..PineShelf.MAX).joinToString(",", "[", "]") { script("s$it") }
        val out = ids(one("pine_off", full, "[${script("new")}," + full.drop(1), full))
        assertEquals(PineShelf.MAX, out.size)
        assertEquals("new", out.first())
        assertEquals("s${PineShelf.MAX - 1}", out.last())
    }

    @Test fun `a script back on the chart elsewhere is not left on the shelf`() {
        val out = ChartWorkspaceMerge.merge(
            obj("""{"pine_scripts":[],"pine_off":[${script("a")}]}"""),
            obj("""{"pine_scripts":[],"pine_off":[${script("a")}]}"""),
            obj("""{"pine_scripts":[${script("a")}],"pine_off":[${script("a")}]}"""),
        )
        assertEquals(emptyList<String?>(), ids(out))
        assertEquals(1, (out["pine_scripts"] as JsonArray).size)
    }

    @Test fun `the new settings come through as they were and a bad one stops nothing else`() {
        val raw = """{"indicators":"ema:20","chart_trade_bar":"bottom","chart_hidden":["rsi","script:x"],"chart_show":{"grid":false,"new":1},"pine_off":[{"id":"x","title":"T","source":"s"}]}"""
        val again = ChartWorkspaceSync.encode(ChartWorkspaceSync.parseEnvelope("""{"workspace":{"version":3,"workspace":$raw}}""").payload)
        for (k in listOf("chart_trade_bar", "chart_hidden", "chart_show", "pine_off")) assertEquals(k, obj(raw)[k], again[k])
        for (k in listOf("chart_trade_bar", "chart_hidden", "chart_show", "pine_off")) for (bad in listOf("null", "7", "[1]", "{}", "\"x\""))
            assertEquals("ema:20", ChartWorkspaceSync.parseEnvelope("""{"workspace":{"workspace":{"indicators":"ema:20","$k":$bad}}}""").payload.indicators)
    }
}
