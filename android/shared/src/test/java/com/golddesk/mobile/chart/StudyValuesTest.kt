package com.golddesk.mobile.chart

import com.golddesk.mobile.data.StudyInfoDto
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Study lengths as every app saves them (web studySettings.ts). */
class StudyValuesTest {
    private fun obj(s: String) = Json.parseToJsonElement(s).jsonObject
    private val none = JsonObject(emptyMap())
    private val mfi = obj("""{"kind":"mfi","period":14}""")
    private val pivots = obj("""{"kind":"pivots","mode":"classic","weekly":false}""")
    private val supertrend = obj("""{"kind":"super_trend","period":10,"multiplier":3.0}""")
    private val list = listOf(StudyInfoDto("mfi", "Money flow", spec = mfi), StudyInfoDto("pivots", "Pivots", spec = pivots), StudyInfoDto("supertrend", "SuperTrend", spec = supertrend),
        StudyInfoDto("atr", "ATR", spec = obj("""{"kind":"atr","period":14}"""), listed = false), StudyInfoDto("stoch", "Stochastic", spec = obj("""{"kind":"stochastic","k_period":14,"d_period":3}""")), StudyInfoDto("old", "Old"))
    private fun p(v: Number) = JsonPrimitive(v)

    @Test fun aStudyIsDrawnWithItsOwnNumbersAndWithoutItsName() {
        val all = obj("""{"mfi":{"period":5,"later":1},"supertrend":{"multiplier":2.5},"stoch":{"k_period":14},"old":{"period":3}}""")
        assertEquals(listOf(obj("""{"kind":"mfi","period":5}"""), obj("""{"key":"pivots"}"""), obj("""{"kind":"super_trend","period":10,"multiplier":2.5}"""), obj("""{"key":"stoch"}"""), obj("""{"key":"old"}"""), obj("""{"key":"unknown"}""")),
            StudyValues.specs(listOf("mfi", "pivots", "supertrend", "stoch", "old", "unknown"), emptyList(), list, all))
        // An ATR's length is in its saved name, and that is the one drawn.
        assertEquals(listOf(obj("""{"kind":"atr","period":7}""")), StudyValues.specs(listOf("atr"), SubChart.parse("atr:7"), list, obj("""{"atr":{"period":30}}""")))
        assertEquals(listOf(obj("""{"key":"atr"}""")), StudyValues.specs(listOf("atr"), SubChart.parse("atr:14"), list, none))
    }

    @Test fun whatAStudyCannotTakeStaysAtItsUsual() {
        for (bad in listOf("0", "-3", "1.5", "501", "\"5\"", "true", "null", "[5]")) assertEquals(bad, mfi, StudyValues.with(mfi, obj("""{"period":$bad}""")))
        assertEquals(pivots, StudyValues.with(pivots, obj("""{"mode":"other","weekly":1,"kind":"mfi"}""")))
        assertEquals("fibonacci", StudyValues.with(pivots, obj("""{"mode":"fibonacci"}"""))["mode"].let { (it as JsonPrimitive).content })
        assertEquals(none, StudyValues.parse("{broken")); assertEquals(none, StudyValues.parse("[1]")); assertEquals(none, StudyValues.parse(""))
        assertEquals(none, StudyValues.of(obj("""{"mfi":3}"""), "mfi"))
    }

    @Test fun onlyWhatIsNotUsualIsKeptAndTheUnknownIsLeftAlone() {
        val from = obj("""{"future":{"a":[1]},"mfi":{"later":1}}""")
        val five = StudyValues.put(from, "mfi", mfi, "period", p(5))!!
        assertEquals(obj("""{"future":{"a":[1]},"mfi":{"later":1,"period":5}}"""), five)
        assertEquals(from, StudyValues.put(five, "mfi", mfi, "period", p(14)))
        assertEquals(none, StudyValues.put(obj("""{"supertrend":{"multiplier":2}}"""), "supertrend", supertrend, "multiplier", p(3)))
        assertNull(StudyValues.put(none, "mfi", mfi, "period", p(0))); assertNull(StudyValues.put(none, "mfi", mfi, "nothing", p(5))); assertNull(StudyValues.put(none, "mfi", mfi, "kind", JsonPrimitive("x")))
    }

    @Test fun aLengthInASavedNameChangesThereToo() {
        val now = StudyValues.Shown(Indicator.parse("ema:34,bb:20"), SubChart.parse("rsi:14,macd:14"), none)
        val rsi = StudyValues.specOf("rsi", list)!!; val bb = StudyValues.specOf(StudyValues.BOLLINGER, list)!!
        val a = StudyValues.change(now, StudyTarget("rsi", 14), rsi, "period", p(7))!!
        assertEquals("rsi:7,macd:14", SubChart.serialise(a.subCharts)); assertEquals(obj("""{"rsi":{"period":7}}"""), a.values)
        val b = StudyValues.change(a, StudyTarget(StudyValues.BOLLINGER, 20), bb, "period", p(34))!!
        assertEquals("ema:34,bb:34", Indicator.serialise(b.indicators))
        assertNull("it could not be read back", StudyValues.change(a, StudyTarget(StudyValues.BOLLINGER, 20), bb, "period", p(1)))
        val c = StudyValues.reset(StudyValues.reset(b, StudyTarget("rsi", 7), rsi), StudyTarget(StudyValues.BOLLINGER, 34), bb)
        assertEquals(now, c)
        // The one in the name wins over the one kept beside it, as on the web.
        assertEquals("7", StudyValues.own(obj("""{"rsi":{"period":30}}"""), StudyTarget("rsi", 7))["period"].toString())
    }

    @Test fun namesSayTheLengths() {
        val all = obj("""{"mfi":{"period":5},"macd":{"fast":5},"stoch":{"k_period":5},"bollinger":{"deviations":2.5},"pivots":{"weekly":true}}""")
        assertEquals(" (5)", StudyValues.suffix("mfi", list, all)); assertEquals("", StudyValues.suffix("supertrend", list, all)); assertEquals(" (classic, weekly instead of daily)", StudyValues.suffix("pivots", list, all))
        fun pane(s: String) = StudyValues.name(SubChart.parse(s).single(), list, all)
        assertEquals("MACD 5/26/9", pane("macd:14")); assertEquals("Stochastic (5, 3)", pane("stoch:14")); assertEquals("ADX 14", pane("adx:14")); assertEquals("RSI 7", pane("rsi:7"))
        assertEquals("Bollinger 20, 2.5", StudyValues.name(Indicator("bb", 20), all)); assertEquals("Bollinger 20", StudyValues.name(Indicator("bb", 20), none))
        assertEquals("MACD 12/26/9", SubChart(SubChart.MACD).label); assertEquals(MacdLengths(), StudyValues.macd(none))
        val t = StudyTarget("rsi", 7); assertEquals(t, StudyTarget.parse(t.id)); assertEquals(StudyTarget("mfi"), StudyTarget.parse(StudyTarget("mfi").id)); assertNull(StudyTarget.parse(StudyKeys.EMA))
    }

    @Test fun whatTheSheetOffers() {
        assertEquals(listOf("Length, in candles", "Distance, in ATRs"), StudyValues.fields(supertrend, none).map { it.label })
        val f = StudyValues.fields(pivots, none); assertEquals(3, f.first { it.name == "mode" }.options.size); assertTrue(f.first { it.name == "weekly" }.onOff)
        assertTrue(StudyValues.fields(obj("""{"kind":"killzones"}"""), none).isEmpty())
    }
}
