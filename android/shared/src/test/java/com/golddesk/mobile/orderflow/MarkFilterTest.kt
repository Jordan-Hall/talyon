package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkFilterTest {
    private fun mark(what: String, q: Long) =
        OfMark(sym = "BTC", what = what, t = 0L, venue = -1, p = 100L, q = q, aggressor = 1, resting = null, lo = 0L, hi = 0L, n = 1L)

    private val marks = listOf(
        mark("large_lot", 1), mark("sweep", 2), mark("stop_run", 3), mark("iceberg", 4),
        mark("absorption", 5), mark("pulled", 6), mark("wall", 7),
    )

    @Test
    fun hiddenKindsAreDropped() {
        val kept = MarkFilter.keep(marks, setOf("sweep", "wall"), MarkLevel.NORMAL)
        assertEquals(listOf("large_lot", "stop_run", "iceberg", "absorption", "pulled"), kept.map { it.what })
        // hiding every kind leaves nothing, whatever the level
        assertTrue(MarkFilter.keep(marks, MarkFilter.KINDS.toSet(), MarkLevel.BUSY).isEmpty())
    }

    @Test
    fun normalKeepsEverythingNotHidden() {
        assertEquals(marks, MarkFilter.keep(marks, emptySet(), MarkLevel.NORMAL))
        assertEquals(marks.size, MarkFilter.keep(marks, emptySet(), MarkLevel.NORMAL).size)
    }

    @Test
    fun quietDropsTheSmallerHalf() {
        val normal = MarkFilter.keep(marks, emptySet(), MarkLevel.NORMAL)
        val quiet = MarkFilter.keep(marks, emptySet(), MarkLevel.QUIET)
        // the median of 1..7 is 4: the sizes below it go
        assertEquals(listOf(4L, 5L, 6L, 7L), quiet.map { it.q })
        assertTrue(quiet.size < normal.size)
    }

    @Test
    fun quietMedianIsOfTheMarksLeftAfterHiding() {
        // hiding the two biggest leaves 1..5, whose median is 3: sizes 1 and 2 go
        val kept = MarkFilter.keep(marks, setOf("wall", "pulled"), MarkLevel.QUIET)
        assertEquals(listOf(3L, 4L, 5L), kept.map { it.q })
    }

    @Test
    fun busyKeepsAtLeastAsManyAsNormal() {
        val normal = MarkFilter.keep(marks, setOf("iceberg"), MarkLevel.NORMAL)
        val busy = MarkFilter.keep(marks, setOf("iceberg"), MarkLevel.BUSY)
        assertTrue(busy.size >= normal.size)
        assertEquals(normal, busy)
    }

    @Test
    fun emptyInputGivesEmptyOutput() {
        for (level in MarkLevel.values()) {
            assertTrue(MarkFilter.keep(emptyList(), emptySet(), level).isEmpty())
        }
    }
}
