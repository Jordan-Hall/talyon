package com.golddesk.mobile

import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.ageLabel
import com.golddesk.mobile.data.Level
import com.golddesk.mobile.data.Markup
import com.golddesk.mobile.data.TrendLine
import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test

class MarkupLayersTest {
    @Test fun decodesRustGapLifecycleAndOlderPayloads() {
        val old = Json.decodeFromString<Markup>("""{"symbol":"XAUUSD"}""")
        assertTrue(old.gaps.isEmpty())
        val m = Json.decodeFromString<Markup>("""{"gaps":[{"formed_at":120,"active_from":240,"lo":100.0,"hi":102.0,"bullish":false,"inverted":true,"fill_fraction":0.5}]}""")
        val g = m.gaps.single()
        assertEquals(120L, g.formedAt)
        assertEquals(240L, g.activeFrom)
        assertFalse(g.bullish)
        assertTrue(g.inverted)
        assertEquals(0.5, g.fillFraction, 0.0)
    }

    @Test fun unconfirmedLevelsAndBrokenLinesCannotDisplaceActiveMarkup() {
        val model = ChartModel(60)
        val active = TrendLine(0, 100.0, 600, 100.0, touches = 3, score = 0.7)
        val weak = Level(100.0, 99.0, 101.0, touches = 1, score = 100.0)
        val confirmed = weak.copy(touches = 3, score = 4.0)
        model.markup = Markup(
            levels = listOf(weak, confirmed),
            trendLines = listOf(active.copy(brokenAt = 900, score = 1.0), active.copy(touches = 2), active),
        )
        assertEquals(listOf(active), model.orderedMarkup().trendLines)
        assertEquals(listOf(confirmed), model.orderedMarkup().levels)
        model.markup = Markup()
        assertTrue(model.orderedMarkup().trendLines.isEmpty())
    }

    @Test fun aLevelCarriesWhenItFormedAndWhenItWasLastTested() {
        val l = Json.decodeFromString<Level>(
            """{"price":100.0,"lo":99.0,"hi":101.0,"first_time":600,"last_time":1800}""")
        assertEquals(600L, l.firstTime)
        assertEquals(1800L, l.lastTime)
        // Payloads from an engine that predates the fields still decode.
        assertEquals(0L, Json.decodeFromString<Level>("""{"price":1.0,"lo":0.0,"hi":2.0}""").firstTime)
    }

    @Test fun ageReadsInTheLargestUnitThatFits() {
        val model = ChartModel(60)
        model.nowMs = 1_000_000_000_000
        val now = model.nowMs / 1000
        assertEquals("now", ageLabel(model, now - 30))
        assertEquals("5m", ageLabel(model, now - 5 * 60))
        assertEquals("4h", ageLabel(model, now - 4 * 3600))
        assertEquals("3d", ageLabel(model, now - 3 * 86400))
    }

    @Test fun anAgeThatCannotBeTrueIsNotShown() {
        val model = ChartModel(60)
        // No clock yet: better a label without an age than an age of 55 years.
        assertNull(ageLabel(model, 1_000_000))
        model.nowMs = 1_000_000_000_000
        assertNull(ageLabel(model, model.nowMs / 1000 + 60))
        assertNull(ageLabel(model, 0))
    }
}
