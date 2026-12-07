package com.golddesk.mobile.widget

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AccountWidgetModelTest {
    private val now = 10_000_000L
    private fun snap(today: Double? = 12.5, connected: Boolean = true, atMs: Long = now) =
        WidgetSnapshot(equity = 10_240.0, currency = "GBP", today = today, connected = connected, armed = true, atMs = atMs)

    @Test
    fun nullSnapshotAsksToConnect() {
        val m = AccountWidgetModel.of(null, now)
        assertEquals(AccountWidgetModel("", "", null, "Open the app to connect an account", ""), m)
    }

    @Test
    fun upDay() {
        val s = snap(today = 12.5)
        val m = AccountWidgetModel.of(s, now)
        assertEquals(true, m.todayUp)
        assertEquals(WidgetWords.equityLine(s), m.equity)
        assertEquals(WidgetWords.todayLine(s), m.today)
        assertEquals("Armed · nothing open", m.state)
        assertEquals("", m.age)
    }

    @Test
    fun downDay() {
        val m = AccountWidgetModel.of(snap(today = -8.0), now)
        assertEquals(false, m.todayUp)
    }

    @Test
    fun todayUnknown() {
        val m = AccountWidgetModel.of(snap(today = null), now)
        assertNull(m.todayUp)
        assertEquals("Today: open the app", m.today)
    }

    @Test
    fun disconnected() {
        val m = AccountWidgetModel.of(snap(connected = false), now)
        assertEquals("Not connected", m.state)
    }

    @Test
    fun staleAge() {
        assertEquals("Stale · updated 31 min ago", AccountWidgetModel.of(snap(atMs = now - 31 * 60_000L), now).age)
        assertEquals(true, AccountWidgetModel.of(snap(atMs = now - 10 * 60_000L), now).age.startsWith("Stale · updated "))
    }

    @Test
    fun labelAndChangeReadOnOneLine() {
        assertEquals("Equity · GBP", AccountWidgetModel.label(WidgetSnapshot(currency = "GBP")))
        assertEquals("Equity", AccountWidgetModel.label(WidgetSnapshot()))
        assertEquals("▲ +3.20 today", AccountWidgetModel.change(WidgetSnapshot(today = 3.2), cents = true, words = true))
        assertEquals("▼ −3", AccountWidgetModel.change(WidgetSnapshot(today = -3.2), cents = false, words = false))
        assertEquals("Today —", AccountWidgetModel.change(WidgetSnapshot(), cents = true, words = false))
    }
}
