package com.golddesk.mobile.widget

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GuardWidgetModelTest {
    private val now = 10_000_000L
    private fun snap(used: Double = 0.0, limit: Double = 0.0, atMs: Long = now) =
        WidgetSnapshot(equity = 10_240.0, currency = "GBP", connected = true, lossUsed = used, lossLimit = limit, atMs = atMs)

    @Test
    fun nullSnapshotAsksToConnect() {
        assertEquals(GuardWidgetModel("Open the app to connect an account", 0f, false, ""), GuardWidgetModel.of(null, now))
    }

    @Test
    fun noLimit() {
        val m = GuardWidgetModel.of(snap(used = 50.0, limit = 0.0), now)
        assertEquals("No daily limit set", m.line)
        assertEquals(0f, m.used, 0.0001f)
        assertFalse(m.stopped)
    }

    @Test
    fun partUsed() {
        val s = snap(used = 30.0, limit = 120.0)
        val m = GuardWidgetModel.of(s, now)
        assertEquals(0.25f, m.used, 0.0001f)
        assertFalse(m.stopped)
        assertEquals(WidgetWords.guardLine(s), m.line)
    }

    @Test
    fun limitReached() {
        val m = GuardWidgetModel.of(snap(used = 120.0, limit = 120.0), now)
        assertEquals(1f, m.used, 0.0001f)
        assertTrue(m.stopped)
        assertEquals("Stopped for today", m.line)
    }

    @Test
    fun overLimitIsClampedToFull() {
        val m = GuardWidgetModel.of(snap(used = 150.0, limit = 120.0), now)
        assertEquals(1f, m.used, 0.0001f)
        assertTrue(m.stopped)
    }

    @Test
    fun staleAge() {
        assertEquals("Stale · updated 31 min ago", GuardWidgetModel.of(snap(used = 10.0, limit = 100.0, atMs = now - 31 * 60_000L), now).age)
        assertEquals("", GuardWidgetModel.of(snap(used = 10.0, limit = 100.0), now).age)
    }
}
