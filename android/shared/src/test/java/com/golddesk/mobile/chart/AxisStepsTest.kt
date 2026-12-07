package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The price axis has been a wall of numbers three times. The cause each time
 * was arithmetic, not layout, so the arithmetic is pinned here.
 */
class AxisStepsTest {

    /** Grid lines a range produces at a given step. */
    private fun lines(range: Double, step: Double) = (range / step).toInt()

    @Test
    fun `a step divides the range into roughly the lines asked for`() {
        // BTC on M15: a few thousand dollars across the screen.
        val step = niceStep(3250.0, 12)
        val n = lines(3250.0, step)
        // Never more than asked for — more lines than fit is the wall of
        // numbers — but close to it: MT5 fills the axis and we should too.
        assertTrue("12 lines wanted, got $n at step $step", n in 8..12)
    }

    @Test
    fun `the range is divided once, not twice`() {
        // The bug: callers passed range / wanted and niceStep divided again by
        // its own targetLines, so the step came out targetLines times too small
        // and the axis drew ~70 labels instead of ~12.
        val wanted = 12
        val range = 3250.0
        val correct = niceStep(range, wanted)
        val doubleDivided = niceStep(range / wanted)
        assertTrue(
            "dividing twice must not be mistaken for correct: $correct vs $doubleDivided",
            lines(range, doubleDivided) > lines(range, correct) * 3,
        )
    }

    @Test
    fun `steps are round numbers at every scale`() {
        for ((range, wanted) in listOf(0.005 to 6, 0.5 to 6, 45.0 to 8, 3250.0 to 12, 250_000.0 to 10)) {
            val step = niceStep(range, wanted)
            val mag = Math.pow(10.0, Math.floor(Math.log10(step)))
            val norm = step / mag
            assertTrue("step $step for range $range is off the ladder", norm in listOf(1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0))
            assertTrue("step $step produces no lines for range $range", lines(range, step) >= 2)
            assertTrue("step $step overshoots $wanted lines for range $range", lines(range, step) <= wanted)
        }
    }

    @Test
    fun `a degenerate range never divides by zero`() {
        assertTrue(niceStep(0.0, 6) > 0)
        assertTrue(niceStep(-5.0, 6) > 0)
        assertTrue(niceStep(100.0, 0) > 0)
    }

    /** MT5 shows about 18 price levels on a phone screen; so should we. */
    @Test
    fun `the ladder gets close to the label count asked for`() {
        // Ranges taken from real charts: gold on M15, BTC on D1.
        for ((range, wanted) in listOf(30.0 to 22, 2462.0 to 22, 100.0 to 18, 0.0123 to 20)) {
            val n = lines(range, niceStep(range, wanted))
            assertTrue("$range wanted $wanted labels, got $n", n >= wanted * 0.6)
            assertTrue("$range wanted $wanted labels, got $n", n <= wanted)
        }
    }

    @Test
    fun `fractional steps keep a decimal`() {
        assertEquals(0, decimalsFor(5.0))
        assertEquals(1, decimalsFor(1.5))
        assertEquals(1, decimalsFor(2.5))
        assertEquals(2, decimalsFor(0.25))
        assertEquals(3, decimalsFor(0.005))
    }

    @Test
    fun `time steps are round clock intervals`() {
        val m15 = 900L
        // A screen holding about four hours wants labels roughly every 40min.
        assertEquals(3600L, niceTimeStep(2400.0, m15))
        // Zoomed in to an hour on M15: the bar interval itself.
        assertEquals(900L, niceTimeStep(700.0, m15))
        // Zoomed right out: whole days.
        assertEquals(86_400L, niceTimeStep(70_000.0, m15))
        for (s in TIME_STEPS) assertTrue("$s is not a clock step", s % 60 == 0L)
    }

    @Test
    fun `a time step is never finer than one bar`() {
        // There is nothing to label between two bars, so a daily chart must not
        // be handed a 15-minute step however far it is zoomed in.
        val d1 = 86_400L
        assertTrue(niceTimeStep(60.0, d1) >= d1)
        assertTrue(niceTimeStep(1.0, 900L) >= 900L)
    }

    @Test
    fun `an enormous span still returns a usable step`() {
        assertTrue(niceTimeStep(1e12, 900L) > 0)
    }
}

/**
 * The time axis reads as a clock, so its labels are clock times — including
 * across a weekend gap, where there is no bar to hang a label on.
 */
class TimeTicksTest {
    @Test
    fun `ticks land on whole steps of the clock`() {
        // 09:07 to 12:03, every 30 minutes: the first label is 09:30, not 09:07.
        val from = 1_789_000_020L // arbitrary, mid-minute
        val ticks = timeAxisTicks(from, from + 3 * 3600, 1_800)
        assertTrue(ticks.isNotEmpty())
        for (t in ticks) assertEquals(0L, t.time % 1_800)
        assertTrue(ticks.first().time >= from)
    }

    @Test
    fun `a day boundary is flagged so it can be dated rather than clocked`() {
        val midnight = 1_789_084_800L - 1_789_084_800L % 86_400L
        val ticks = timeAxisTicks(midnight - 7_200, midnight + 7_200, 3_600)
        val starts = ticks.filter { it.startsDay }
        assertEquals(1, starts.size)
        assertEquals(midnight, starts.first().time)
    }

    @Test
    fun `a gap in the bars does not lose its labels`() {
        // The window spans a weekend: no bars over it, but the axis still has
        // to say which days are being skipped.
        // This one is exactly midnight, so both ends of an inclusive three-day
        // window are labelled: four days, not three.
        val friday = 1_789_084_800L
        val ticks = timeAxisTicks(friday, friday + 3 * 86_400, 86_400)
        assertEquals(4, ticks.size)
        assertTrue(ticks.all { it.startsDay })
        assertEquals(friday, ticks.first().time)
    }

    /** H1 bars from Friday 10:00 to 21:00, then Sunday 22:00 onwards (UTC). */
    private fun weekendSeries(): BarSeries {
        val friday = 1_789_084_800L
        val bars = (10 until 21).map { friday + it * 3600L } + (0 until 30).map { friday + 2 * 86_400L + 22 * 3600L + it * 3600L }
        return BarSeries(3600).apply { replaceAll(bars.map { com.golddesk.mobile.data.CoreBar(it, 1.0, 1.0, 1.0, 1.0, 0.0) }) }
    }

    @Test
    fun `a weekend gap does not use up the labels`() {
        // The phone, 16 Nov: a window over the weekend labelled only "22:00".
        // Every 2-hour tick across the two closed days piled onto the one-bar
        // gap and the allowance ran out there.
        val s = weekendSeries()
        val from = s.times[0]
        val to = s.times[s.size - 1]
        val ticks = timeAxisTicks(from, to, 7_200, maxLabels = 12, openAt = s::openAt)
        assertTrue("labels after the gap: $ticks", ticks.count { it.time >= s.times[11] } >= 6)
        for (t in ticks) assertEquals("tick ${t.time} is in the closed market", t.time, s.openAt(t.time))
        // The first label after the weekend says which day it is.
        val firstAfter = ticks.first { it.time >= s.times[11] }
        assertTrue(firstAfter.startsDay)
    }

    @Test
    fun `open at moves a time in a gap to the reopen`() {
        val s = weekendSeries()
        assertEquals(s.times[3], s.openAt(s.times[3]))
        assertEquals(s.times[3] + 1800, s.openAt(s.times[3] + 1800))
        assertEquals(s.times[11], s.openAt(s.times[10] + 3600))
        assertEquals(s.times[11], s.openAt(s.times[10] + 86_400))
    }

    @Test
    fun `it never returns more labels than the axis has room for`() {
        val ticks = timeAxisTicks(0, 86_400 * 365, 3_600, maxLabels = 12)
        assertEquals(12, ticks.size)
    }

    @Test
    fun `an empty or backwards window has no labels`() {
        assertTrue(timeAxisTicks(100, 100, 60).isEmpty())
        assertTrue(timeAxisTicks(500, 100, 60).isEmpty())
        assertTrue(timeAxisTicks(0, 1000, 0).isEmpty())
    }
}
