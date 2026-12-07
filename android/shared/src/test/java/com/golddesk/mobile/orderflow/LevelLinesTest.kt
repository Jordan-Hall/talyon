package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LevelLinesTest {
    // Prices in cents (pd 2).
    private val reply = """{"ok":true,"levels":[""" +
        """{"day_start":0,"poc":5000,"vah":5600,"val":4400,"naked":true},""" +
        """{"day_start":86400000,"poc":6000,"vah":6500,"val":5500,"naked":false}]}"""

    @Test
    fun latestSessionGivesItsLevelsAndOlderNakedPocsGiveNPoc() {
        val lines = LevelLines.parse(reply, pd = 2)
        assertEquals(listOf("nPOC", "POC", "VAH", "VAL"), lines.map { it.label })
        assertEquals(listOf(50.0, 60.0, 65.0, 55.0), lines.map { it.price })
    }

    @Test
    fun anOlderSessionThatIsNotNakedGivesNoLine() {
        val text = """{"ok":true,"levels":[""" +
            """{"day_start":0,"poc":5000,"vah":5600,"val":4400,"naked":false},""" +
            """{"day_start":86400000,"poc":6000,"vah":6500,"val":5500,"naked":false}]}"""
        assertEquals(listOf("POC", "VAH", "VAL"), LevelLines.parse(text, pd = 2).map { it.label })
    }

    @Test
    fun offsetShiftsEveryPrice() {
        val lines = LevelLines.parse(reply, pd = 2, offset = -1.5)
        assertEquals(listOf(48.5, 58.5, 63.5, 53.5), lines.map { it.price })
    }

    @Test
    fun levelsMapToTheChartsPriceRangeAndOutOfRangeOnesAreDropped() {
        val lines = listOf(LevelLine(100.0, "POC"), LevelLine(150.0, "VAH"), LevelLine(250.0, "VAL"), LevelLine(200.0, "nPOC"))
        val placed = LevelLines.place(lines, priceMin = 100.0, priceMax = 200.0, plotHeight = 400f)
        assertEquals(listOf("POC", "VAH", "nPOC"), placed.map { it.label })
        assertEquals(400f, placed[0].y, 1e-3f)
        assertEquals(200f, placed[1].y, 1e-3f)
        assertEquals(0f, placed[2].y, 1e-3f)
    }

    @Test
    fun yMappingMatchesTheChartsAxis() {
        assertEquals(200f, LevelLines.yOf(150.0, 100.0, 200.0, 400f), 1e-3f)
        // a flat range does not divide by zero: the level sits on the bottom edge
        assertEquals(400f, LevelLines.yOf(10.0, 10.0, 10.0, 400f), 1e-3f)
    }

    @Test
    fun emptyAndMalformedRepliesGiveNoLines() {
        assertTrue(LevelLines.parse(null, 2).isEmpty())
        assertTrue(LevelLines.parse("", 2).isEmpty())
        assertTrue(LevelLines.parse("not json", 2).isEmpty())
        assertTrue(LevelLines.parse("""{"ok":false,"error":"x"}""", 2).isEmpty())
        assertTrue(LevelLines.parse("""{"ok":true,"levels":[]}""", 2).isEmpty())
    }
}
