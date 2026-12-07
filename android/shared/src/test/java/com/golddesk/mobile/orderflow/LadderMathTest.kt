package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LadderMathTest {
    @Test
    fun barsScaleToTheLargestVisibleSize() {
        val bid = longArrayOf(10, 50, 25, 0)
        val ask = longArrayOf(5, 100, 0, 40)
        val bars = LadderMath.bars(bid, ask, 0, 3)
        // the largest visible size is 100 (an ask): it is a full bar, the rest are fractions of it
        assertEquals(0.1, bars.bid[0], 1e-9)
        assertEquals(0.5, bars.bid[1], 1e-9)
        assertEquals(0.25, bars.bid[2], 1e-9)
        assertEquals(0.0, bars.bid[3], 1e-9)
        assertEquals(0.05, bars.ask[0], 1e-9)
        assertEquals(1.0, bars.ask[1], 1e-9)
        assertEquals(0.0, bars.ask[2], 1e-9)
        assertEquals(0.4, bars.ask[3], 1e-9)
    }

    @Test
    fun rowsOutsideTheVisibleRangeGetNothing() {
        val bid = longArrayOf(100, 10, 20)
        val ask = longArrayOf(0, 0, 0)
        val bars = LadderMath.bars(bid, ask, 1, 2)
        // row 0 is not visible, so it does not set the scale and is not drawn
        assertEquals(0.0, bars.bid[0], 1e-9)
        assertEquals(0.5, bars.bid[1], 1e-9)
        assertEquals(1.0, bars.bid[2], 1e-9)
    }

    @Test
    fun emptyOrZeroInputGivesZeroNeverNaN() {
        val empty = LadderMath.bars(LongArray(0), LongArray(0), 0, 10)
        assertEquals(0, empty.bid.size)
        assertEquals(0, empty.ask.size)

        val zeros = LadderMath.bars(longArrayOf(0, 0), longArrayOf(0, 0), 0, 1)
        assertTrue(zeros.bid.all { it == 0.0 })
        assertTrue(zeros.ask.all { it == 0.0 })

        val negative = LadderMath.bars(longArrayOf(-5, 3), longArrayOf(-1, 0), 0, 1)
        assertEquals(0.0, negative.bid[0], 1e-9)
        assertEquals(1.0, negative.bid[1], 1e-9)
        assertEquals(0.0, negative.ask[0], 1e-9)

        // a range that is empty or lies off the ladder
        val off = LadderMath.bars(longArrayOf(7), longArrayOf(7), 5, 9)
        assertEquals(0.0, off.bid[0], 1e-9)
        assertEquals(0.0, off.ask[0], 1e-9)
        val inverted = LadderMath.bars(longArrayOf(7), longArrayOf(7), 1, 0)
        assertEquals(0.0, inverted.bid[0], 1e-9)

        // every fraction is a real number between 0 and 1
        for (f in listOf(zeros.bid, negative.bid, negative.ask)) {
            for (v in f) { assertFalse(v.isNaN()); assertTrue(v in 0.0..1.0) }
        }
    }

    @Test
    fun fractionIsClampedAndSafe() {
        assertEquals(0.0, LadderMath.fraction(5, 0.0), 1e-9)
        assertEquals(0.0, LadderMath.fraction(5, Double.NaN), 1e-9)
        assertEquals(1.0, LadderMath.fraction(9, 4.0), 1e-9)
        assertEquals(0.0, LadderMath.fraction(0, 4.0), 1e-9)
    }
}
