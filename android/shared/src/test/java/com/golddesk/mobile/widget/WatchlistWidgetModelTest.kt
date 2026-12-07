package com.golddesk.mobile.widget

import org.junit.Assert.assertEquals
import org.junit.Test

class WatchlistWidgetModelTest {
    private fun row(i: Int) = WatchRow(symbol = "S$i", label = "L$i", price = 1.0 + i, changePct = 0.1, digits = 2)

    @Test
    fun upMarketShowsArrowAndSign() {
        val r = WatchRow(symbol = "XAUUSD", label = "Gold", price = 3912.4, changePct = 0.42, digits = 2)
        assertEquals("Gold  3,912.40  ▲ +0.42%", WatchlistWidgetModel.line(r))
    }

    @Test
    fun downMarketShowsArrowAndMinus() {
        val r = WatchRow(symbol = "BTCUSD", label = "Bitcoin", price = 68250.5, changePct = -1.5, digits = 1)
        assertEquals("Bitcoin  68,250.5  ▼ −1.50%", WatchlistWidgetModel.line(r))
    }

    @Test
    fun unknownChangeShowsDash() {
        val r = WatchRow(symbol = "EURUSD", label = "Euro", price = 1.0834, changePct = null, digits = 5)
        assertEquals("Euro  1.08340  —", WatchlistWidgetModel.line(r))
    }

    @Test
    fun unknownPriceShowsDashAndNameFallsBackToSymbol() {
        val r = WatchRow(symbol = "XAGUSD", label = "", price = 0.0, changePct = null, digits = 3)
        assertEquals("XAGUSD  —  —", WatchlistWidgetModel.line(r))
    }

    @Test
    fun digitsSetDecimalsAndFlatChangeIsZero() {
        val r = WatchRow(symbol = "X", label = "X", price = 2.5, changePct = 0.0, digits = 4)
        assertEquals("X  2.5000  0.00%", WatchlistWidgetModel.line(r))
    }

    @Test
    fun noRowsAsksToOpenTheApp() {
        assertEquals("Open the app to load your markets", WatchlistWidgetModel.of(null).empty)
        assertEquals("Open the app to load your markets", WatchlistWidgetModel.of(WidgetSnapshot()).empty)
        assertEquals("", WatchlistWidgetModel.of(WidgetSnapshot(watch = listOf(row(1)))).empty)
    }

    @Test
    fun withWatchKeepsOtherFieldsAndCapsAtEight() {
        val s = WidgetSnapshot(equity = 10_240.0, currency = "GBP", connected = true, armed = true, openNet = 12.5, atMs = 99L)
        val rows = (1..10).map { row(it) }
        val out = WidgetData.withWatch(s, rows)
        assertEquals(rows.take(8), out.watch)
        assertEquals(s.copy(watch = out.watch), out)
        assertEquals(10_240.0, out.equity, 0.0)
        assertEquals("GBP", out.currency)
        assertEquals(true, out.connected)
        assertEquals(99L, out.atMs)
    }

    @Test
    fun changeComesFromTodaysCandlesAndPriceFromTheQuote() {
        val day = 86_400_000L
        val now = 20_000 * day + 10 * 3_600_000L // 10:00 UTC
        val start = (now / day) * day / 1000
        val bars = listOf(
            WidgetBar(start - 900, 99.0, 99.0, 99.0, 99.0), // yesterday: not used
            WidgetBar(start, 100.0, 101.0, 99.5, 100.5),
            WidgetBar(start + 900, 100.5, 102.0, 100.0, 101.5),
        )
        val s = WidgetSnapshot(
            watch = listOf(WatchRow("XAUUSD", "Gold", 90.0, null, 2), WatchRow("BTCUSD", "Bitcoin", 50.0, -1.0, 1)),
            quotes = mapOf("XAUUSD" to WidgetQuote(bid = 102.0, ask = 102.2)),
        )
        val m = WatchlistWidgetModel.of(s, { if (it == "XAUUSD") CandleSet("XAUUSD", "M15", now, bars) else null }, now)
        assertEquals(102.0, m.rows[0].price, 1e-9)
        assertEquals(2.0, m.rows[0].changePct!!, 1e-9)
        // No candles: the card's own price and change stay.
        assertEquals(50.0, m.rows[1].price, 1e-9)
        assertEquals(-1.0, m.rows[1].changePct!!, 1e-9)
    }
}
