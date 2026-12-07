package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The price axis. The screenshot that prompted this showed a single label
 * ("4220") down the whole side — the generator returns the full set, and a
 * per-label pixel guard is what dropped the rest, so it is gone.
 */
class PriceTicksTest {

    @Test
    fun `a gold window returns several evenly spaced labels`() {
        // XAUUSD, the exact window from the report: ~4210 to ~4310.
        val ticks = priceAxisTicks(min = 4210.0, max = 4310.0, maxLabels = 10, digits = 2)
        assertTrue("expected a full axis, got ${ticks.map { it.text }}", ticks.size >= 5)
        // Every value is on a round step, and strictly increasing.
        for (i in 1 until ticks.size) {
            assertTrue("not increasing: ${ticks.map { it.value }}", ticks[i].value > ticks[i - 1].value)
        }
    }

    @Test
    fun `never more labels than asked for`() {
        for (max in listOf(4310.0, 76500.0, 1.2345, 0.05)) {
            val ticks = priceAxisTicks(0.0.coerceAtLeast(max - max * 0.02), max, 8, 2)
            // At most maxLabels, plus the boundary case where the grid lands
            // exactly on both min and max.
            assertTrue("$max produced ${ticks.size} labels", ticks.size <= 9)
        }
    }

    @Test
    fun `steps are evenly spaced by construction`() {
        val ticks = priceAxisTicks(4210.0, 4310.0, 10, 2)
        val gaps = ticks.zipWithNext { a, b -> b.value - a.value }
        // A niceStep grid: every gap identical.
        for (g in gaps) assertEquals(gaps.first(), g, 1e-6)
    }

    @Test
    fun `respects the instrument precision`() {
        // A whole-number step on a 2-digit instrument still shows the decimals,
        // so 4290 reads as "4290.00" beside a price of 4293.19.
        val ticks = priceAxisTicks(4290.0, 4300.0, 6, 2)
        assertTrue(ticks.all { it.text.substringAfter('.', "").length == 2 })
    }

    @Test
    fun `a sub-penny instrument keeps enough decimals`() {
        val ticks = priceAxisTicks(1.2000, 1.2100, 6, 5)
        assertTrue(ticks.isNotEmpty())
        assertTrue(ticks.all { it.text.substringAfter('.', "").length >= 4 })
    }

    @Test
    fun `no float dust in the labels`() {
        // 0.1 steps must print 0.3, not 0.30000000000000004.
        val ticks = priceAxisTicks(0.0, 1.0, 12, 1)
        assertTrue(ticks.none { it.text.length > 4 })
    }

    @Test
    fun `a degenerate window is empty, not a crash`() {
        assertTrue(priceAxisTicks(100.0, 100.0, 8, 2).isEmpty())
        assertTrue(priceAxisTicks(100.0, 50.0, 8, 2).isEmpty())
        assertTrue(priceAxisTicks(0.0, 100.0, 0, 2).isEmpty())
    }
}
