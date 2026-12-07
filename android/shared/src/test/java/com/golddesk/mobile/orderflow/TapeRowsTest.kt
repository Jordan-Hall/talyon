package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TapeRowsTest {
    // lot 1000000, qd 8: one lot = 0.01 coin. pd 2: prices in cents.
    private fun print(ms: Long, side: Int, lots: Long, price: Long = 6_791_240, fills: Long = 1, levels: Long = 1) =
        OfPrint(ms, 0, side, price, lots, fills, levels, price, price)

    private fun rows(prints: List<OfPrint>, min: Double = 0.0, big: Double = 1.0, off: Double = 0.0, max: Int = 60) =
        TapeRows.of(prints, min, big, off, 1_000_000L, 8, 2, max)

    @Test fun filtersByMinimumSize() {
        val r = rows(listOf(print(1, 1, 1), print(2, 1, 10), print(3, -1, 50)), min = 0.1)
        assertEquals(2, r.size)
        assertTrue(r.all { it.size >= 0.1 })
    }

    @Test fun newestFirst() {
        val r = rows(listOf(print(1, 1, 10), print(3, -1, 10), print(2, 1, 10)))
        assertEquals(listOf(3L, 2L, 1L), r.map { it.timeMs })
    }

    @Test fun plainAndSweepText() {
        val plain = rows(listOf(print(1, 1, 42))).single()
        assertEquals("▲ 0.42 at 67,912.4", plain.text)
        val sweep = rows(listOf(print(1, -1, 310, 6_790_500, fills = 7, levels = 3))).single()
        assertEquals("▼ 3.10 at 67,905.0 · 7 fills, 3 levels", sweep.text)
        assertFalse(sweep.buy)
    }

    @Test fun priceShiftedByOffset() {
        val r = rows(listOf(print(1, 1, 42)), off = -12.4).single()
        assertEquals(67_912.4 - 12.4, r.price, 1e-6)
        assertEquals("▲ 0.42 at 67,900.0", r.text)
    }

    @Test fun bigMarking() {
        val r = rows(listOf(print(1, 1, 99), print(2, 1, 100)), big = 1.0)
        assertTrue(r[0].big)
        assertFalse(r[1].big)
    }

    @Test fun capsRows() {
        val r = rows((1L..100L).map { print(it, 1, 10) }, max = 5)
        assertEquals(5, r.size)
        assertEquals(100L, r.first().timeMs)
    }
}
