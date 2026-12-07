package com.golddesk.mobile.ui

import com.golddesk.mobile.ui.ReplayFraming.Box
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReplayFramingTest {
    @Test
    fun aLongTradeFollowsTheLastSixtyCandlesWhilePlaying() {
        val f = ReplayFraming.frame(start = 10, cursor = 200, total = 400, last = 400)
        assertEquals(140.0, f.first, 0.0)
        assertEquals((ReplayFraming.FOLLOW_BARS + ReplayFraming.AHEAD_BARS).toDouble(), f.width, 0.0)
    }

    @Test
    fun earlyInATradeTheFrameStartsJustBeforeIt() {
        val f = ReplayFraming.frame(start = 10, cursor = 30, total = 400, last = 400)
        assertEquals(8.0, f.first, 0.0)
    }

    @Test
    fun theWholeTradeShowsAtTheEndAndForShortTrades() {
        val end = ReplayFraming.frame(start = 10, cursor = 400, total = 400, last = 400)
        assertEquals(8.0, end.first, 0.0)
        assertEquals(395.0, end.width, 0.0)
        val short = ReplayFraming.frame(start = 10, cursor = 20, total = 50, last = 50)
        assertEquals(8.0, short.first, 0.0)
        assertEquals(45.0, short.width, 0.0)
    }

    @Test
    fun aFarStopStaysOffTheScaleButTheEntryAlwaysJoins() {
        val reach = ReplayFraming.reach(2000.0, 2010.0)
        assertEquals(7.5, reach, 1e-9)
        val levels = ReplayFraming.scaled(entry = 1990.0, others = listOf(2015.0, 1900.0), lo = 2000.0, hi = 2010.0, reach = reach)
        assertEquals(listOf(1990.0, 2015.0), levels)
    }

    @Test
    fun whilePlayingAFarEntryStaysOffTheScaleToo() {
        val reach = ReplayFraming.reach(2100.0, 2110.0)
        assertEquals(emptyList<Double>(), ReplayFraming.scaled(2000.0, listOf(1990.0), 2100.0, 2110.0, reach, following = true))
        assertEquals(listOf(2105.0), ReplayFraming.scaled(2105.0, emptyList(), 2100.0, 2110.0, reach, following = true))
        assertEquals(listOf(2000.0), ReplayFraming.scaled(2000.0, listOf(1990.0), 2100.0, 2110.0, reach, following = false))
    }

    @Test
    fun edgeSaysWhichSideAnOffScaleLevelLies() {
        assertEquals(1, ReplayFraming.edge(2020.0, 2000.0, 2010.0))
        assertEquals(-1, ReplayFraming.edge(1990.0, 2000.0, 2010.0))
        assertEquals(0, ReplayFraming.edge(2005.0, 2000.0, 2010.0))
    }

    private fun place(lineY: Float, above: Boolean, placed: List<Box>, maxX: Float = 400f) =
        ReplayFraming.place(x = 100f, lineY = lineY, w = 50f, h = 10f, above = above, gap = 2f, pad = 2f,
            placed = placed, minX = 0f, maxX = maxX, top = 0f, bottom = 300f)

    private fun touches(b: Box, lineY: Float) = b.bottom >= lineY - 2f - 2f - 0.01f && b.top <= lineY + 2f + 2f + 0.01f

    @Test
    fun aLabelSitsOnItsOwnSideFirst() {
        val b = place(100f, above = true, placed = emptyList())!!
        assertTrue(b.bottom <= 100f + 2f)
        assertTrue(touches(b, 100f))
    }

    @Test
    fun aBlockedLabelMovesToTheOtherSideOfItsLine() {
        val first = place(100f, above = true, placed = emptyList())!!
        val second = place(100f, above = true, placed = listOf(first))!!
        assertTrue(second.top >= 100f - 2f)
        assertTrue(touches(second, 100f))
    }

    @Test
    fun withBothSidesTakenItMovesAlongItsLine() {
        val a = place(100f, true, emptyList())!!
        val b = place(100f, true, listOf(a))!!
        val c = place(100f, true, listOf(a, b))
        assertNotNull(c)
        assertTrue(c!!.left != a.left)
        assertTrue(touches(c, 100f))
    }

    @Test
    fun aLabelWithNoRoomBesideItsLineIsLeftOut() {
        // A plot only one label wide: both sides taken, nowhere along the line to go.
        val narrow = 60f
        val a = place(100f, true, emptyList(), maxX = narrow)!!
        val b = place(100f, true, listOf(a), maxX = narrow)!!
        assertNull(place(100f, true, listOf(a, b), maxX = narrow))
    }

    @Test
    fun aLabelNeverLeavesThePlot() {
        val b = place(3f, above = true, placed = emptyList())!!
        assertTrue(b.top >= 0f)
    }

    @Test
    fun shortTradeFrameCentersTradeWithReadableCandleWidth() {
        // A 6-bar trade at index 180..185 (total 186): instead of showing 40+ bars before entry
        // and cramming the trade onto the right wall, center it with ~14 bars before and ~10 after.
        val f = ReplayFraming.tradeFrame(start = 140, entryIndex = 180, exitIndex = 185, total = 186)
        assertTrue("starts closer to entry (${f.first})", f.first >= 158.0)
        assertTrue("trade is not squashed onto the right edge (width=${f.width})", f.width in 30.0..44.0)
        assertTrue("entry sits comfortably inside view", 180.0 > f.first + 8.0)
        assertTrue("exit has breathing room on the right", 185.0 < f.first + f.width - 6.0)
    }
}
