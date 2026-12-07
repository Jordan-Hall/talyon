package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SnapshotMergeTest {
    private val day = TodayState(startEquity = 300.0, equity = listOf(300.0, 280.0, 260.0), lossLimitPct = 3.0,
        days = listOf(DayClose(1L, 310.0)))
    private val read = CoreState(login = 10000001, server = "Demo", equity = 260.0,
        engine = EngineStatus(armed = true), dailyTarget = DailyTargetState(day = "2026-11-16"), today = day)

    @Test fun `a snapshot keeps the day, the target and the engine from the last read`() {
        val merged = withHeld(CoreState(login = 10000001, server = "Demo", equity = 257.5), read)
        assertEquals(true, merged.engine.armed)
        assertEquals("2026-11-16", merged.dailyTarget?.day)
        assertEquals(3.0, merged.today!!.lossLimitPct, 0.0)
        assertEquals(listOf(310.0), merged.today!!.days.map { it.equity })
        // The line ends with equity now.
        assertEquals(listOf(300.0, 280.0, 257.5), merged.today!!.equity)
    }

    @Test fun `another account's day is not carried over`() {
        val merged = withHeld(CoreState(login = 1, server = "Other", equity = 50.0), read)
        assertNull(merged.today)
        assertEquals(true, merged.engine.armed)
    }

    @Test fun `a full read with its own day wins`() {
        val fresh = read.copy(today = day.copy(lossLimitPct = 0.0))
        assertEquals(0.0, withHeld(fresh, read).today!!.lossLimitPct, 0.0)
    }
}
