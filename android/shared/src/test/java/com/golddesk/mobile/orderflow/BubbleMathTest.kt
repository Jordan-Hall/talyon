package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.sqrt

class BubbleMathTest {
    private fun dots(prices: LongArray, buys: LongArray, sells: LongArray, mode: BubbleMode, minLots: Long = 1, coinsPerLot: Double = 1.0) =
        BubbleMath.dots(prices, buys, sells, prices.size, mode, minLots, coinsPerLot)

    /** The radius rule the chart has always used: 7 dp times the square root of coins, clamped to 2.5..18 dp, as a fraction of 18. */
    private fun expected(coins: Double) = (7.0 * sqrt(coins) / 18.0).coerceIn(2.5 / 18.0, 1.0)

    @Test
    fun totalSizesAreUnchanged() {
        val d = dots(longArrayOf(100), longArrayOf(4), longArrayOf(0), BubbleMode.TOTAL)
        assertEquals(1, d.size)
        assertEquals(100L, d[0].price)
        assertEquals(4L, d[0].value)
        assertEquals(expected(4.0), d[0].size, 1e-9)
        // the clamps: a huge dot is the full size, a tiny one stops at the minimum radius
        assertEquals(1.0, dots(longArrayOf(100), longArrayOf(1000), longArrayOf(0), BubbleMode.TOTAL)[0].size, 1e-9)
        assertEquals(2.5 / 18.0, dots(longArrayOf(100), longArrayOf(1), longArrayOf(0), BubbleMode.TOTAL, coinsPerLot = 0.01)[0].size, 1e-9)
    }

    @Test
    fun totalDrawsBuyAndSellDotsSeparately() {
        val d = dots(longArrayOf(100), longArrayOf(1), longArrayOf(1), BubbleMode.TOTAL)
        assertEquals(listOf(1L, -1L), d.map { it.value })
        assertEquals(listOf(expected(1.0), expected(1.0)), d.map { it.size })
        // a side below the smallest size is not drawn
        val small = dots(longArrayOf(100), longArrayOf(1), longArrayOf(3), BubbleMode.TOTAL, minLots = 2)
        assertEquals(listOf(-3L), small.map { it.value })
    }

    @Test
    fun deltaSignsFollowTheNetSide() {
        val d = dots(longArrayOf(100, 101), longArrayOf(5, 1), longArrayOf(2, 4), BubbleMode.DELTA)
        assertEquals(2, d.size)
        assertEquals(100L, d[0].price)
        assertEquals(3L, d[0].value)
        assertEquals(101L, d[1].price)
        assertEquals(-3L, d[1].value)
        // sized by the size of the net, whichever way it points
        assertEquals(expected(3.0), d[0].size, 1e-9)
        assertEquals(expected(3.0), d[1].size, 1e-9)
    }

    @Test
    fun deltaUsesTheNetNotTheTotal() {
        val d = dots(longArrayOf(100), longArrayOf(0), longArrayOf(4), BubbleMode.DELTA, coinsPerLot = 0.5)
        assertEquals(listOf(-4L), d.map { it.value })
        assertEquals(expected(2.0), d[0].size, 1e-9)
    }

    @Test
    fun zeroDeltaIsSkipped() {
        assertTrue(dots(longArrayOf(100), longArrayOf(2), longArrayOf(2), BubbleMode.DELTA).isEmpty())
        // even when the smallest size is zero, a zero net draws nothing
        assertTrue(dots(longArrayOf(100), longArrayOf(2), longArrayOf(2), BubbleMode.DELTA, minLots = 0).isEmpty())
    }

    @Test
    fun deltaBelowTheSmallestSizeIsSkipped() {
        assertTrue(dots(longArrayOf(100), longArrayOf(1), longArrayOf(0), BubbleMode.DELTA, minLots = 2).isEmpty())
    }

    @Test
    fun emptyInputGivesNoDots() {
        val none = LongArray(0)
        assertTrue(dots(none, none, none, BubbleMode.TOTAL).isEmpty())
        assertTrue(dots(none, none, none, BubbleMode.DELTA).isEmpty())
    }
}
