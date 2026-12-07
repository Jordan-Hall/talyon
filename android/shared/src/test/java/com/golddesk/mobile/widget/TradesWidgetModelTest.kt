package com.golddesk.mobile.widget

import org.junit.Assert.assertEquals
import org.junit.Test

class TradesWidgetModelTest {
    private val now = 10_000_000L
    private fun row(i: Int) = WidgetRow(symbol = "XAUUSD", buy = true, lots = 0.02, net = i.toDouble())
    private fun snap(rows: List<WidgetRow> = emptyList(), more: Int = 0, atMs: Long = now) =
        WidgetSnapshot(equity = 10_240.0, currency = "GBP", connected = true, armed = true, openNet = 12.5, rows = rows, moreRows = more, atMs = atMs)

    @Test
    fun nullSnapshotAsksToConnect() {
        val m = TradesWidgetModel.of(null, now)
        assertEquals(TradesWidgetModel("Open trades", emptyList(), "", "Open the app to connect an account", ""), m)
    }

    @Test
    fun noTrades() {
        val m = TradesWidgetModel.of(snap(), now)
        assertEquals("Open trades", m.header)
        assertEquals(emptyList<String>(), m.rows)
        assertEquals("", m.more)
        assertEquals("Nothing open", m.empty)
        assertEquals("", m.age)
    }

    @Test
    fun threeTrades() {
        val rows = listOf(row(1), row(2), row(3))
        val m = TradesWidgetModel.of(snap(rows), now)
        assertEquals("Open trades · " + com.golddesk.mobile.ui.moneyWords(12.5, ""), m.header)
        assertEquals(rows.map { WidgetWords.tradeRow(it) }, m.rows)
        assertEquals(3, m.rows.size)
        assertEquals("", m.more)
        assertEquals("", m.empty)
    }

    @Test
    fun moreThanEightShowsEightAndTheCount() {
        val rows = (1..8).map { row(it) }
        val m = TradesWidgetModel.of(snap(rows, more = 4), now)
        assertEquals(8, m.rows.size)
        assertEquals("and 4 more", m.more)
    }

    @Test
    fun staleAge() {
        assertEquals("Stale · updated 31 min ago", TradesWidgetModel.of(snap(listOf(row(1)), atMs = now - 31 * 60_000L), now).age)
    }
}
