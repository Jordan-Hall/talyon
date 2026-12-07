package com.golddesk.mobile

import com.golddesk.mobile.chart.StudyDrawing
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.data.ChartStudiesResponse
import com.golddesk.mobile.data.StudyFailureDto
import com.golddesk.mobile.data.StudyLineDto
import com.golddesk.mobile.data.StudyOutputDto
import org.junit.Assert.*
import org.junit.Test

class StudyDrawingTest {
    private fun drawn(key: String, vararg v: Double?) = StudyOutputDto(key = key, pane = "sub", lines = listOf(StudyLineDto("x", v.toList())))

    @Test fun asksOnceForEachStudyAndNeverForTheProfile() {
        assertEquals(listOf("adx", "mfi"), StudyDrawing.keys(setOf("mfi", "tpo", "adx"), listOf(SubChart("adx"), SubChart("rsi"))))
    }

    @Test fun aFailureCostsOnlyItself() {
        val answer = ChartStudiesResponse(listOf(drawn("mfi", 50.0)), listOf(StudyFailureDto(1, "unknown study"), StudyFailureDto(9, "?")))
        assertEquals(setOf("gone"), StudyDrawing.failed(listOf("mfi", "gone"), answer))
    }

    @Test fun stochAndStochRsiHaveTheirOwnPanes() {
        val have = listOf(SubChart("stoch"))
        val panes = StudyDrawing.ownPanes(listOf(drawn("stochrsi", 1.0), drawn("stoch", 1.0), drawn("off", 1.0)), setOf("stochrsi", "stoch"), have)
        assertEquals(listOf("stochrsi"), panes.map { it.kind })
    }

    @Test fun theScaleFitsWhatIsShownAndNeverInventsValues() {
        assertNull(StudyDrawing.scale(drawn("obv", null, null), 0, 1))
        assertEquals(2.0..8.0, StudyDrawing.scale(drawn("atr", 99.0, 2.0, 8.0), 1, 2))
        assertEquals(0.0..100.0, StudyDrawing.scale(drawn("mfi", 40.0).copy(range = listOf(0.0, 100.0)), 0, 0))
        assertEquals(0.0..3.0, StudyDrawing.scale(drawn("awesome", 1.0, 3.0).copy(roles = listOf("histogram")), 0, 1))
        val flat = StudyDrawing.scale(drawn("cmf", 5.0), 0, 0)!!
        assertTrue(flat.start < 5.0 && flat.endInclusive > 5.0)
    }

    @Test fun volumeStudiesSayWhatTheirVolumeIs() {
        assertEquals("Money flow, tick volume", StudyDrawing.paneName(StudyOutputDto(key = "mfi", name = "Money flow", volume = true)))
        assertEquals("Candle delta, estimated from candles", StudyDrawing.paneName(StudyOutputDto(key = "cvd", name = "Candle delta", volume = true)))
    }
}
